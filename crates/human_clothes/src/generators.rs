//! Garment generators built from the hm08 helper ranges.
//!
//! Each generator starts from a helper group of the reference body.
//! Each result uses fitting groups that exist in the reference body.
//! Each result passes `validate_clothing_mesh` before it returns.
//! All positions are in metres in the reference-body space.

use crate::fitting::validate_clothing_mesh;
use crate::generate::{
    MeshBuilder, Submesh, boundary_loops, clip_y, expanded_vertex_uvs, extract_group,
    offset_positions, smooth_normals,
};
use crate::mesh::ClothingMesh;
use human_core::geometry::BaseModel;
use human_core::{ErrorCode, HumanError, HumanResult, Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// Returns a geometry error for a generator.
fn geometry_error(pointer: impl Into<String>, message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanGeometry, pointer, message)
}

/// Returns an error when one option value is not finite.
fn check_options(values: &[f32], pointer: &str, message: &str) -> HumanResult<()> {
    if values.iter().any(|value| !value.is_finite()) {
        return Err(geometry_error(pointer, message));
    }
    Ok(())
}

/// Returns the lowest body vertex height of the reference body in metres.
///
/// A missing body group or an empty body group returns an error.
fn body_min_y(reference: &BaseModel) -> HumanResult<f32> {
    let pointer = human_core::error::pointer_child("/generators/groups", "body");
    let Some(body) = reference.groups.get("body") else {
        return Err(geometry_error(pointer, "reference group 'body' is missing"));
    };
    if body.is_empty() {
        return Err(geometry_error(
            pointer,
            "reference group 'body' must be nonempty",
        ));
    }
    let mut minimum = f32::INFINITY;
    for &vertex in body {
        let Some(position) = reference.logical_positions.get(vertex as usize) else {
            return Err(geometry_error(
                pointer,
                "reference group 'body' vertex index is outside the reference body",
            ));
        };
        if !position.is_finite() {
            return Err(geometry_error(
                pointer,
                "reference group 'body' position must be finite",
            ));
        }
        minimum = minimum.min(position.y);
    }
    Ok(minimum)
}

/// Returns a group map that holds the first `count` builder vertices under one name.
fn single_group(name: &str, count: usize) -> BTreeMap<String, Vec<u32>> {
    let mut groups = BTreeMap::new();
    groups.insert(name.to_string(), (0..count as u32).collect());
    groups
}

/// Appends one source polygon to a builder at a vertex offset.
///
/// Only triangles and quads are valid source polygons.
fn append_polygon(
    builder: &mut MeshBuilder,
    vertices: &[u32],
    offset: u32,
    group: &str,
    pointer: &str,
) -> HumanResult<()> {
    match vertices {
        [a, b, c] => builder.add_tri(*a + offset, *b + offset, *c + offset, group),
        [a, b, c, d] => builder.add_quad(*a + offset, *b + offset, *c + offset, *d + offset, group),
        _ => {
            return Err(geometry_error(
                pointer,
                "source polygon must have three or four corners",
            ));
        }
    }
    Ok(())
}

/// Options for the trousers generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrousersOptions {
    /// The waist height of the top cut in metres.
    pub waist_y: f32,
    /// The ankle height of the bottom cut in metres.
    pub ankle_y: f32,
    /// The clearance from the tights surface in metres.
    pub clearance: f32,
    /// The length of each cuff strip in metres.
    pub cuff_drop: f32,
    /// The radius of the drawstring tube in metres.
    pub drawstring_radius: f32,
}

impl Default for TrousersOptions {
    /// Returns the default trousers options.
    fn default() -> Self {
        Self {
            waist_y: 0.12,
            ankle_y: -0.66,
            clearance: 0.006,
            cuff_drop: 0.025,
            drawstring_radius: 0.004,
        }
    }
}

/// Generates trousers from the tights helper group.
///
/// The tights clip between the waist and the ankle and take the clearance offset.
/// A waistband strip rises from the top boundary loop.
/// A drawstring tube runs around the middle of the waistband.
/// Cuff strips extend the remaining boundary loops downward.
/// Every vertex belongs to the `helper-tights` fitting group.
/// Every polygon carries the `trousers` render group.
pub fn trousers(reference: &BaseModel, opts: &TrousersOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[
            opts.waist_y,
            opts.ankle_y,
            opts.clearance,
            opts.cuff_drop,
            opts.drawstring_radius,
        ],
        "/generators/trousers/options",
        "trousers options must be finite",
    )?;
    let tights = extract_group(reference, "helper-tights")?;
    let below_waist = clip_y(&tights, false, opts.waist_y, false);
    let clipped = clip_y(&below_waist, true, opts.ankle_y, false);
    if clipped.positions.is_empty() || clipped.polygons.is_empty() {
        return Err(geometry_error(
            "/generators/trousers",
            "trousers clipping produced no surface",
        ));
    }
    let normals = smooth_normals(&clipped.positions, &clipped.polygons)?;
    let body = Submesh {
        positions: offset_positions(&clipped.positions, &normals, opts.clearance),
        uvs: clipped.uvs.clone(),
        polygons: clipped.polygons.clone(),
    };
    let body_uvs = expanded_vertex_uvs(&body);
    let loops = boundary_loops(&body.positions, &body.polygons)?;
    if loops.is_empty() {
        return Err(geometry_error(
            "/generators/trousers",
            "trousers clipping produced no boundary loop",
        ));
    }
    let mut top_index = 0usize;
    let mut top_mean_y = f32::NEG_INFINITY;
    for (index, loop_vertices) in loops.iter().enumerate() {
        let mean_y = loop_vertices
            .iter()
            .map(|&vertex| body.positions[vertex as usize].y)
            .sum::<f32>()
            / loop_vertices.len() as f32;
        if mean_y > top_mean_y {
            top_mean_y = mean_y;
            top_index = index;
        }
    }
    let top_loop = loops[top_index].clone();
    let mut builder = MeshBuilder::from_submesh(&body);
    for polygon in &mut builder.polygons {
        polygon.group = "trousers".to_string();
    }
    let waistband_top: Vec<u32> = top_loop
        .iter()
        .map(|&vertex| {
            let position = body.positions[vertex as usize];
            let raised = position + Vec3::new(0.0, 0.03, 0.0) + normals[vertex as usize] * 0.004;
            builder.add_vertex(raised, body_uvs[vertex as usize])
        })
        .collect();
    for index in 0..top_loop.len() {
        let next = (index + 1) % top_loop.len();
        builder.add_quad(
            top_loop[index],
            top_loop[next],
            waistband_top[next],
            waistband_top[index],
            "trousers",
        );
    }
    let mut axis = Vec3::ZERO;
    for &vertex in &top_loop {
        axis += body.positions[vertex as usize];
    }
    axis /= top_loop.len() as f32;
    let mut rings: Vec<[u32; 6]> = Vec::with_capacity(top_loop.len());
    for (index, &vertex) in top_loop.iter().enumerate() {
        let base = body.positions[vertex as usize];
        let center = base + normals[vertex as usize] * 0.007 + Vec3::new(0.0, 0.015, 0.0);
        let radial_raw = Vec3::new(base.x - axis.x, 0.0, base.z - axis.z);
        let radial = if radial_raw.length() > 1e-9 {
            radial_raw / radial_raw.length()
        } else {
            Vec3::X
        };
        let mut ring = [0u32; 6];
        for (side, slot) in ring.iter_mut().enumerate() {
            let angle = side as f32 * std::f32::consts::TAU / 6.0;
            let offset = (radial * angle.cos() + Vec3::Y * angle.sin()) * opts.drawstring_radius;
            let uv = Vec2::new(index as f32 / top_loop.len() as f32, side as f32 / 6.0);
            *slot = builder.add_vertex(center + offset, uv);
        }
        rings.push(ring);
    }
    for index in 0..rings.len() {
        let next = (index + 1) % rings.len();
        for side in 0..6 {
            let next_side = (side + 1) % 6;
            builder.add_quad(
                rings[index][side],
                rings[next][side],
                rings[next][next_side],
                rings[index][next_side],
                "trousers",
            );
        }
    }
    for (index, loop_vertices) in loops.iter().enumerate() {
        if index == top_index {
            continue;
        }
        let mut centroid = Vec3::ZERO;
        for &vertex in loop_vertices {
            centroid += body.positions[vertex as usize];
        }
        centroid /= loop_vertices.len() as f32;
        let mut cuff: Vec<u32> = Vec::with_capacity(loop_vertices.len());
        for &vertex in loop_vertices {
            let position = body.positions[vertex as usize];
            let lowered = Vec3::new(
                centroid.x + (position.x - centroid.x) * 0.99,
                position.y - opts.cuff_drop,
                centroid.z + (position.z - centroid.z) * 0.99,
            );
            cuff.push(builder.add_vertex(lowered, body_uvs[vertex as usize]));
        }
        for index in 0..loop_vertices.len() {
            let next = (index + 1) % loop_vertices.len();
            builder.add_quad(
                loop_vertices[index],
                loop_vertices[next],
                cuff[next],
                cuff[index],
                "trousers",
            );
        }
    }
    let count = builder.positions.len();
    let mesh = builder.finish(single_group("helper-tights", count));
    validate_clothing_mesh(reference, &mesh)?;
    Ok(mesh)
}

/// Options for the shoes generator.
///
/// Lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoesOptions {
    /// The clearance from the tights surface in metres.
    pub clearance: f32,
    /// The ankle height of the top cut in metres.
    pub ankle_y: f32,
    /// The extra thickness below bottom-facing vertices in metres.
    pub sole_thickness: f32,
}

impl Default for ShoesOptions {
    /// Returns the default shoes options.
    fn default() -> Self {
        Self {
            clearance: 0.004,
            ankle_y: -0.66,
            sole_thickness: 0.012,
        }
    }
}

/// Generates shoes from the lower part of the tights helper group.
///
/// The tights clip below the ankle and take the clearance offset.
/// Bottom-facing vertices additionally move down by the sole thickness.
/// Each foot then grounds on the lowest body vertex.
/// UV coordinates remap planar per foot into the left or right shoe region.
/// Every vertex belongs to the `helper-tights` fitting group.
/// Every polygon carries the `shoes` render group.
pub fn shoes(reference: &BaseModel, opts: &ShoesOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[opts.clearance, opts.ankle_y, opts.sole_thickness],
        "/generators/shoes/options",
        "shoes options must be finite",
    )?;
    let tights = extract_group(reference, "helper-tights")?;
    let clipped = clip_y(&tights, false, opts.ankle_y, false);
    if clipped.positions.is_empty() || clipped.polygons.is_empty() {
        return Err(geometry_error(
            "/generators/shoes",
            "shoes clipping produced no surface",
        ));
    }
    let normals = smooth_normals(&clipped.positions, &clipped.polygons)?;
    let mut positions = offset_positions(&clipped.positions, &normals, opts.clearance);
    for (index, normal) in normals.iter().enumerate() {
        if normal.y < -0.5 {
            positions[index].y -= opts.sole_thickness;
        }
    }
    let sole_y = body_min_y(reference)?;
    for left_side in [true, false] {
        let mut side_min_y = f32::INFINITY;
        for position in &positions {
            if (position.x < 0.0) == left_side {
                side_min_y = side_min_y.min(position.y);
            }
        }
        if !side_min_y.is_finite() {
            continue;
        }
        let shift = sole_y - side_min_y;
        for position in positions.iter_mut() {
            if (position.x < 0.0) == left_side {
                position.y += shift;
            }
        }
    }
    if positions.iter().any(|position| !position.is_finite()) {
        return Err(geometry_error(
            "/generators/shoes",
            "shoe positions must be finite",
        ));
    }
    let mut bounds: [[f32; 4]; 2] = [
        [
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ],
        [
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ],
    ];
    for position in &positions {
        let side = if position.x < 0.0 { 0 } else { 1 };
        bounds[side][0] = bounds[side][0].min(position.x);
        bounds[side][1] = bounds[side][1].max(position.x);
        bounds[side][2] = bounds[side][2].min(position.z);
        bounds[side][3] = bounds[side][3].max(position.z);
    }
    let fraction = |value: f32, minimum: f32, maximum: f32| {
        if maximum - minimum > 1e-9 {
            (value - minimum) / (maximum - minimum)
        } else {
            0.5
        }
    };
    let mut builder = MeshBuilder::new();
    for (index, position) in positions.iter().enumerate() {
        let left = position.x < 0.0;
        let side = if left { 0 } else { 1 };
        let [min_x, max_x, min_z, max_z] = bounds[side];
        let base_u = if left { 0.05 } else { 0.55 };
        let u = base_u + 0.40 * fraction(position.x, min_x, max_x);
        let fraction_z = fraction(position.z, min_z, max_z);
        let v = if normals[index].y < -0.35 {
            0.05 + 0.20 * fraction_z
        } else {
            0.35 + 0.60 * fraction_z
        };
        builder.add_vertex(*position, Vec2::new(u, v));
    }
    for polygon in &clipped.polygons {
        let vertices: Vec<u32> = polygon
            .corners
            .iter()
            .map(|corner| corner.logical_vertex)
            .collect();
        append_polygon(&mut builder, &vertices, 0, "shoes", "/generators/shoes")?;
    }
    let count = builder.positions.len();
    let mesh = builder.finish(single_group("helper-tights", count));
    validate_clothing_mesh(reference, &mesh)?;
    Ok(mesh)
}

/// Options for the tunic generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TunicOptions {
    /// The waist height of the top cut in metres.
    pub waist_y: f32,
    /// The clearance of the top from the tights surface in metres.
    pub clearance: f32,
    /// The radial flare factor at the skirt hem.
    pub skirt_flare: f32,
    /// The clearance of the skirt from its helper surface in metres.
    pub skirt_clearance: f32,
    /// The half height of the belt band around the waist in metres.
    pub belt_half_height: f32,
}

impl Default for TunicOptions {
    /// Returns the default tunic options.
    fn default() -> Self {
        Self {
            waist_y: 0.12,
            clearance: 0.006,
            skirt_flare: 1.22,
            skirt_clearance: 0.008,
            belt_half_height: 0.025,
        }
    }
}

/// Generates a tunic from the tights and skirt helper groups.
///
/// The top clips the tights at the waist and takes the clearance offset.
/// The bottom scales the skirt radially toward the hem and takes its clearance offset.
/// Polygons fully inside the belt band carry the `belt` render group.
/// All other polygons carry the `tunic` render group.
/// The result also returns the sorted vertex indices of the belt polygons.
pub fn tunic(reference: &BaseModel, opts: &TunicOptions) -> HumanResult<(ClothingMesh, Vec<u32>)> {
    check_options(
        &[
            opts.waist_y,
            opts.clearance,
            opts.skirt_flare,
            opts.skirt_clearance,
            opts.belt_half_height,
        ],
        "/generators/tunic/options",
        "tunic options must be finite",
    )?;
    let tights = extract_group(reference, "helper-tights")?;
    let top_clipped = clip_y(&tights, true, opts.waist_y, false);
    if top_clipped.positions.is_empty() || top_clipped.polygons.is_empty() {
        return Err(geometry_error(
            "/generators/tunic",
            "tunic top clipping produced no surface",
        ));
    }
    let top_normals = smooth_normals(&top_clipped.positions, &top_clipped.polygons)?;
    let top = Submesh {
        positions: offset_positions(&top_clipped.positions, &top_normals, opts.clearance),
        uvs: top_clipped.uvs.clone(),
        polygons: top_clipped.polygons.clone(),
    };
    let skirt = extract_group(reference, "helper-skirt")?;
    if skirt.positions.is_empty() {
        return Err(geometry_error(
            "/generators/tunic",
            "skirt helper group must be nonempty",
        ));
    }
    let mut axis_sum = Vec3::ZERO;
    let mut axis_count = 0usize;
    for position in &skirt.positions {
        if position.y > 0.10 {
            axis_sum += *position;
            axis_count += 1;
        }
    }
    if axis_count == 0 {
        for position in &skirt.positions {
            axis_sum += *position;
            axis_count += 1;
        }
    }
    let axis = axis_sum / axis_count as f32;
    let hem_y = skirt
        .positions
        .iter()
        .map(|position| position.y)
        .fold(f32::INFINITY, f32::min);
    let hem_span = opts.waist_y - hem_y;
    let scaled: Vec<Vec3> = skirt
        .positions
        .iter()
        .map(|position| {
            let factor = if hem_span > 1e-6 {
                1.0 + (opts.skirt_flare - 1.0)
                    * ((opts.waist_y - position.y) / hem_span).clamp(0.0, 1.0)
            } else {
                opts.skirt_flare
            };
            Vec3::new(
                axis.x + (position.x - axis.x) * factor,
                position.y,
                axis.z + (position.z - axis.z) * factor,
            )
        })
        .collect();
    let skirt_normals = smooth_normals(&scaled, &skirt.polygons)?;
    let skirt_positions = offset_positions(&scaled, &skirt_normals, opts.skirt_clearance);
    let mut builder = MeshBuilder::from_submesh(&top);
    let top_positions = builder.positions.clone();
    let mut belt_vertices: BTreeSet<u32> = BTreeSet::new();
    for polygon in &mut builder.polygons {
        let is_belt = polygon.corners.iter().all(|corner| {
            (top_positions[corner.logical_vertex as usize].y - opts.waist_y).abs()
                <= opts.belt_half_height
        });
        if is_belt {
            polygon.group = "belt".to_string();
            for corner in &polygon.corners {
                belt_vertices.insert(corner.logical_vertex);
            }
        } else {
            polygon.group = "tunic".to_string();
        }
    }
    let top_count = builder.positions.len() as u32;
    let skirt_uvs = expanded_vertex_uvs(&skirt);
    for (position, uv) in skirt_positions.iter().zip(skirt_uvs.iter()) {
        builder.add_vertex(*position, *uv);
    }
    for polygon in &skirt.polygons {
        let vertices: Vec<u32> = polygon
            .corners
            .iter()
            .map(|corner| corner.logical_vertex)
            .collect();
        append_polygon(
            &mut builder,
            &vertices,
            top_count,
            "tunic",
            "/generators/tunic",
        )?;
    }
    let mut groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    groups.insert("helper-tights".to_string(), (0..top_count).collect());
    let total_count = builder.positions.len() as u32;
    groups.insert(
        "helper-skirt".to_string(),
        (top_count..total_count).collect(),
    );
    let mesh = builder.finish(groups);
    validate_clothing_mesh(reference, &mesh)?;
    let belt_ids: Vec<u32> = belt_vertices.into_iter().collect();
    Ok((mesh, belt_ids))
}

/// Options for the belt generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeltOptions {
    /// The waist height of the belt centre in metres.
    pub waist_y: f32,
    /// The half height of the belt band in metres.
    pub half_height: f32,
    /// The clearance from the tights surface in metres.
    pub clearance: f32,
}

impl Default for BeltOptions {
    /// Returns the default belt options.
    fn default() -> Self {
        Self {
            waist_y: 0.12,
            half_height: 0.028,
            clearance: 0.012,
        }
    }
}

/// Generates a belt band from the tights helper group.
///
/// The tights clip to the band around the waist and take the clearance offset.
/// Every vertex belongs to the `helper-tights` fitting group.
/// Every polygon carries the `belt` render group.
pub fn belt(reference: &BaseModel, opts: &BeltOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[opts.waist_y, opts.half_height, opts.clearance],
        "/generators/belt/options",
        "belt options must be finite",
    )?;
    let tights = extract_group(reference, "helper-tights")?;
    let above_lower = clip_y(&tights, true, opts.waist_y - opts.half_height, false);
    let clipped = clip_y(&above_lower, false, opts.waist_y + opts.half_height, false);
    if clipped.positions.is_empty() || clipped.polygons.is_empty() {
        return Err(geometry_error(
            "/generators/belt",
            "belt clipping produced no surface",
        ));
    }
    let normals = smooth_normals(&clipped.positions, &clipped.polygons)?;
    let body = Submesh {
        positions: offset_positions(&clipped.positions, &normals, opts.clearance),
        uvs: clipped.uvs.clone(),
        polygons: clipped.polygons.clone(),
    };
    let mut builder = MeshBuilder::from_submesh(&body);
    for polygon in &mut builder.polygons {
        polygon.group = "belt".to_string();
    }
    let count = builder.positions.len();
    let mesh = builder.finish(single_group("helper-tights", count));
    validate_clothing_mesh(reference, &mesh)?;
    Ok(mesh)
}

/// Options for the buckle generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuckleOptions {
    /// The waist height of the buckle centre in metres.
    pub waist_y: f32,
    /// The width of the buckle box in metres.
    pub width: f32,
    /// The height of the buckle box in metres.
    pub height: f32,
    /// The depth of the buckle box in metres.
    pub depth: f32,
    /// The lift from the front tights surface in metres.
    pub lift: f32,
}

impl Default for BuckleOptions {
    /// Returns the default buckle options.
    fn default() -> Self {
        Self {
            waist_y: 0.12,
            width: 0.07,
            height: 0.045,
            depth: 0.008,
            lift: 0.016,
        }
    }
}

/// Generates a buckle box at the front of the waist.
///
/// The front offset comes from the highest tights surface near the waist.
/// Each box face owns four vertices.
pub fn buckle(reference: &BaseModel, opts: &BuckleOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[opts.waist_y, opts.width, opts.height, opts.depth, opts.lift],
        "/generators/buckle/options",
        "buckle options must be finite",
    )?;
    let pointer = human_core::error::pointer_child("/generators/groups", "helper-tights");
    let Some(tights) = reference.groups.get("helper-tights") else {
        return Err(geometry_error(
            pointer,
            "reference group 'helper-tights' is missing",
        ));
    };
    let mut front_z = f32::NEG_INFINITY;
    for &vertex in tights {
        let Some(position) = reference.logical_positions.get(vertex as usize) else {
            return Err(geometry_error(
                pointer,
                "reference group 'helper-tights' vertex index is outside the reference body",
            ));
        };
        if !position.is_finite() {
            return Err(geometry_error(
                pointer,
                "reference group 'helper-tights' position must be finite",
            ));
        }
        if (position.y - opts.waist_y).abs() <= 0.03 {
            front_z = front_z.max(position.z);
        }
    }
    if !front_z.is_finite() {
        return Err(geometry_error(
            "/generators/buckle",
            "no tights vertices near the waist front",
        ));
    }
    let center = Vec3::new(0.0, opts.waist_y, front_z + opts.lift);
    let half_width = opts.width / 2.0;
    let half_height = opts.height / 2.0;
    let half_depth = opts.depth / 2.0;
    type BuckleFace = ([(f32, f32, f32); 4], [(f32, f32); 4]);
    let faces: [BuckleFace; 6] = [
        (
            [
                (-half_width, -half_height, half_depth),
                (half_width, -half_height, half_depth),
                (half_width, half_height, half_depth),
                (-half_width, half_height, half_depth),
            ],
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
        ),
        (
            [
                (half_width, -half_height, -half_depth),
                (-half_width, -half_height, -half_depth),
                (-half_width, half_height, -half_depth),
                (half_width, half_height, -half_depth),
            ],
            [(0.0, 0.0); 4],
        ),
        (
            [
                (half_width, -half_height, half_depth),
                (half_width, -half_height, -half_depth),
                (half_width, half_height, -half_depth),
                (half_width, half_height, half_depth),
            ],
            [(0.0, 0.0); 4],
        ),
        (
            [
                (-half_width, -half_height, -half_depth),
                (-half_width, -half_height, half_depth),
                (-half_width, half_height, half_depth),
                (-half_width, half_height, -half_depth),
            ],
            [(0.0, 0.0); 4],
        ),
        (
            [
                (-half_width, half_height, half_depth),
                (half_width, half_height, half_depth),
                (half_width, half_height, -half_depth),
                (-half_width, half_height, -half_depth),
            ],
            [(0.0, 0.0); 4],
        ),
        (
            [
                (-half_width, -half_height, -half_depth),
                (half_width, -half_height, -half_depth),
                (half_width, -half_height, half_depth),
                (-half_width, -half_height, half_depth),
            ],
            [(0.0, 0.0); 4],
        ),
    ];
    let mut builder = MeshBuilder::new();
    for (corners, uvs) in &faces {
        let mut ids = [0u32; 4];
        for (slot, (corner, uv)) in ids.iter_mut().zip(corners.iter().zip(uvs.iter())) {
            let position = center + Vec3::new(corner.0, corner.1, corner.2);
            *slot = builder.add_vertex(position, Vec2::new(uv.0, uv.1));
        }
        builder.add_quad(ids[0], ids[1], ids[2], ids[3], "buckle");
    }
    let count = builder.positions.len();
    let mesh = builder.finish(single_group("body", count));
    validate_clothing_mesh(reference, &mesh)?;
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::geometry::{Corner, Polygon};
    use human_core::{AssetId, ContentDigest};

    /// Builds a synthetic reference body for the generator tests.
    ///
    /// The body group is one ring at the sole height.
    /// The tights group is an open cylinder with rings around the waist.
    /// The skirt group is an open cone from the waist to the hem.
    fn fixture() -> BaseModel {
        let mut positions: Vec<Vec3> = Vec::new();
        let mut uvs: Vec<Vec2> = Vec::new();
        let mut polygons: Vec<Polygon> = Vec::new();
        let mut body_ids: Vec<u32> = Vec::new();
        for segment in 0..4 {
            let angle = segment as f32 * std::f32::consts::TAU / 4.0;
            body_ids.push(positions.len() as u32);
            positions.push(Vec3::new(0.05 * angle.cos(), -0.817, 0.05 * angle.sin()));
            uvs.push(Vec2::new(segment as f32 / 4.0, 0.0));
        }
        let mut tights_ids: Vec<u32> = Vec::new();
        let ring_heights = [-0.8f32, -0.4, 0.0, 0.10, 0.14, 0.3, 0.6];
        let mut ring_starts: Vec<u32> = Vec::new();
        for (ring, height) in ring_heights.iter().enumerate() {
            ring_starts.push(positions.len() as u32);
            for segment in 0..8 {
                let angle = segment as f32 * std::f32::consts::TAU / 8.0;
                tights_ids.push(positions.len() as u32);
                positions.push(Vec3::new(0.15 * angle.cos(), *height, 0.15 * angle.sin()));
                uvs.push(Vec2::new(
                    segment as f32 / 8.0,
                    ring as f32 / (ring_heights.len() - 1) as f32,
                ));
            }
        }
        for ring in 0..ring_starts.len() - 1 {
            for segment in 0..8u32 {
                let next_segment = (segment + 1) % 8;
                let ids = [
                    ring_starts[ring] + segment,
                    ring_starts[ring] + next_segment,
                    ring_starts[ring + 1] + next_segment,
                    ring_starts[ring + 1] + segment,
                ];
                polygons.push(Polygon {
                    corners: ids
                        .iter()
                        .map(|&vertex| Corner {
                            logical_vertex: vertex,
                            uv: vertex,
                        })
                        .collect(),
                    group: "helper-tights".to_string(),
                });
            }
        }
        let mut skirt_ids: Vec<u32> = Vec::new();
        let skirt_rings = [(0.18f32, 0.16f32), (0.0, 0.20), (-0.3, 0.26), (-0.72, 0.34)];
        let mut skirt_starts: Vec<u32> = Vec::new();
        for (ring, &(height, radius)) in skirt_rings.iter().enumerate() {
            skirt_starts.push(positions.len() as u32);
            for segment in 0..8 {
                let angle = segment as f32 * std::f32::consts::TAU / 8.0;
                skirt_ids.push(positions.len() as u32);
                positions.push(Vec3::new(
                    radius * angle.cos(),
                    height,
                    radius * angle.sin(),
                ));
                uvs.push(Vec2::new(
                    segment as f32 / 8.0,
                    ring as f32 / (skirt_rings.len() - 1) as f32,
                ));
            }
        }
        for ring in 0..skirt_starts.len() - 1 {
            for segment in 0..8u32 {
                let next_segment = (segment + 1) % 8;
                let ids = [
                    skirt_starts[ring] + segment,
                    skirt_starts[ring] + next_segment,
                    skirt_starts[ring + 1] + next_segment,
                    skirt_starts[ring + 1] + segment,
                ];
                polygons.push(Polygon {
                    corners: ids
                        .iter()
                        .map(|&vertex| Corner {
                            logical_vertex: vertex,
                            uv: vertex,
                        })
                        .collect(),
                    group: "helper-skirt".to_string(),
                });
            }
        }
        let mut groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        groups.insert("body".to_string(), body_ids.clone());
        groups.insert("helper-tights".to_string(), tights_ids);
        groups.insert("helper-skirt".to_string(), skirt_ids);
        BaseModel {
            id: AssetId::new("test/fixture").expect("fixture asset id must be valid"),
            digest: ContentDigest([0; 32]),
            logical_positions: positions,
            uvs,
            polygons,
            groups,
            visible_body_vertices: body_ids,
        }
    }

    /// Checks the trousers against the synthetic tights cylinder.
    #[test]
    fn trousers_fit_the_fixture() {
        let reference = fixture();
        let opts = TrousersOptions::default();
        let mesh = trousers(&reference, &opts).expect("trousers should generate");
        validate_clothing_mesh(&reference, &mesh).expect("trousers should validate");
        assert!(
            mesh.positions
                .iter()
                .any(|position| (position.y - opts.waist_y).abs() < 0.02)
        );
        assert!(
            mesh.positions
                .iter()
                .any(|position| (position.y - opts.ankle_y).abs() < 0.02)
        );
        assert!(
            mesh.positions
                .iter()
                .all(|position| position.y >= opts.ankle_y - opts.cuff_drop - 0.01)
        );
        assert_eq!(mesh.groups["helper-tights"].len(), mesh.positions.len());
        assert!(
            mesh.polygons
                .iter()
                .all(|polygon| polygon.group == "trousers")
        );
    }

    /// Checks the shoe sole height against the body sole height.
    #[test]
    fn shoes_ground_on_the_fixture_sole() {
        let reference = fixture();
        let mesh = shoes(&reference, &ShoesOptions::default()).expect("shoes should generate");
        validate_clothing_mesh(&reference, &mesh).expect("shoes should validate");
        let minimum_y = mesh
            .positions
            .iter()
            .map(|position| position.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            (minimum_y - (-0.817)).abs() <= 1e-6,
            "shoe minimum height must equal the body sole height"
        );
        assert_eq!(mesh.groups["helper-tights"].len(), mesh.positions.len());
        assert!(mesh.polygons.iter().all(|polygon| polygon.group == "shoes"));
    }

    /// Checks the tunic belt vertices against the waist band.
    #[test]
    fn tunic_belt_stays_at_the_waist() {
        let reference = fixture();
        let opts = TunicOptions::default();
        let (mesh, belt_ids) = tunic(&reference, &opts).expect("tunic should generate");
        validate_clothing_mesh(&reference, &mesh).expect("tunic should validate");
        assert!(!belt_ids.is_empty());
        for &vertex in &belt_ids {
            let position = mesh.positions[vertex as usize];
            assert!((position.y - opts.waist_y).abs() <= opts.belt_half_height + 0.002);
        }
        let grouped = mesh.groups.values().map(Vec::len).sum::<usize>();
        assert_eq!(grouped, mesh.positions.len());
    }

    /// Checks the belt band and the buckle box against the fixture.
    #[test]
    fn belt_and_buckle_validate() {
        let reference = fixture();
        let belt_opts = BeltOptions::default();
        let belt_mesh = belt(&reference, &belt_opts).expect("belt should generate");
        validate_clothing_mesh(&reference, &belt_mesh).expect("belt should validate");
        assert!(belt_mesh.positions.iter().all(
            |position| (position.y - belt_opts.waist_y).abs() <= belt_opts.half_height + 0.002
        ));
        let buckle_mesh =
            buckle(&reference, &BuckleOptions::default()).expect("buckle should generate");
        validate_clothing_mesh(&reference, &buckle_mesh).expect("buckle should validate");
        assert_eq!(buckle_mesh.positions.len(), 24);
        assert_eq!(buckle_mesh.polygons.len(), 6);
        assert!(
            buckle_mesh
                .polygons
                .iter()
                .all(|polygon| polygon.group == "buckle")
        );
        let front = &buckle_mesh.polygons[0];
        let front_uvs: Vec<Vec2> = front
            .corners
            .iter()
            .map(|corner| buckle_mesh.uvs[corner.uv as usize])
            .collect();
        assert_eq!(front_uvs[0], Vec2::new(0.0, 0.0));
        assert_eq!(front_uvs[1], Vec2::new(1.0, 0.0));
        assert_eq!(front_uvs[2], Vec2::new(1.0, 1.0));
        assert_eq!(front_uvs[3], Vec2::new(0.0, 1.0));
    }
}

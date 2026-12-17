//! What the programs of the base paint through: for each program a rectangle of the skin
//! image and a mesh on it. The mesh has each triangle of the body that shows the program,
//! on both sides, in the region `chart`: the place of a corner on the canvas of the chart
//! is its place on the canvas of the region, so the left side shows the mirror image. A
//! program that paints a band of a region gets its polygons cut at the borders of the band.
//! The features of a region (lips, eyelids, nostril, nails) are more regions of its mesh.

use super::{
    BAND_OVERLAP, Islands, LAYERS, PLACEMENTS, Placement, Program, Region, SIZE, details, eyes,
    lips, mesh::RegionMesh, on_head,
};
use crate::{Vec2, geometry::BaseModel};
use std::collections::BTreeMap;

/// The region of a mesh that has each triangle of the program.
pub const CHART: &str = "chart";

/// The rectangle of the skin image that one program paints, and its mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    /// The left top corner of the rectangle in the skin image, in pixels.
    pub origin: (u32, u32),
    /// Width and height of the rectangle: the size of the image of the program.
    pub size: (u32, u32),
    /// The triangles on the rectangle, from (0, 0) at its left top corner to (1, 1).
    pub mesh: RegionMesh,
}

impl Paint {
    /// The paint of a mesh whose corners are in pixels of the skin image.
    fn of(mut mesh: RegionMesh) -> Option<Self> {
        let first = Vec2::from(*mesh.corners.first()?);
        let (low, high) = mesh
            .corners
            .iter()
            .fold((first, first), |(low, high), corner| {
                (low.min(Vec2::from(*corner)), high.max(Vec2::from(*corner)))
            });
        let low = low.floor().max(Vec2::ZERO);
        let size = (high.ceil().min(Vec2::splat(SIZE as f32)) - low).max(Vec2::ONE);
        mesh.close();
        for corner in &mut mesh.corners {
            *corner = ((Vec2::from(*corner) - low) / size).to_array();
        }
        Some(Self {
            origin: (low.x as u32, low.y as u32),
            size: (size.x as u32, size.y as u32),
            mesh,
        })
    }
}

/// The rows of the canvas of a region that a program of the base owns, and the number of
/// rows of its own canvas, which starts at the row `Program::top`. A band owns the rows
/// from the middle of the rows that it shares with the band before it to the middle of
/// the rows that it shares with the band after it.
pub fn band(programs: &[Program], program: &Program) -> (u32, u32, u32) {
    let bands: Vec<&Program> = programs
        .iter()
        .filter(|other| other.region == program.region)
        .collect();
    let own = bands
        .iter()
        .position(|other| other.name == program.name)
        .expect("a program of its layer");
    let height = program.region.size().1;
    let first = program.top + if own == 0 { 0 } else { BAND_OVERLAP / 2 };
    let (last, end) = bands.get(own + 1).map_or((height, height), |next| {
        (next.top + BAND_OVERLAP / 2, next.top + BAND_OVERLAP)
    });
    (first, last, end - program.top)
}

/// The part of a polygon between two rows of its canvas.
fn between(points: &[Vec2], first: f32, last: f32) -> Vec<Vec2> {
    let cut = |points: &[Vec2], keep: &dyn Fn(Vec2) -> bool, row: f32| {
        let mut result = Vec::with_capacity(points.len() + 2);
        for (index, from) in points.iter().enumerate() {
            let to = points[(index + 1) % points.len()];
            if keep(*from) {
                result.push(*from);
            }
            if keep(*from) != keep(to) {
                let part = (row - from.y) / (to.y - from.y);
                result.push(Vec2::new(from.x + (to.x - from.x) * part, row));
            }
        }
        result
    };
    let below = cut(points, &|point| point.y >= first, first);
    cut(&below, &|point| point.y <= last, last)
}

/// Each place of a polygon of the body in the skin image: its corners, in pixels, and the
/// placement that shows there. A polygon of a part of the head that has an island of its
/// own has a second place in the head island, where a proxy body has that part.
pub(super) fn places(
    model: &BaseModel,
    found: &Islands,
    table: &[usize],
) -> Vec<(Vec<Vec2>, &'static Placement)> {
    // The place of each vertex of the head island in the image.
    let head_points: BTreeMap<u32, Vec2> = model
        .polygons
        .iter()
        .zip(&found.of_polygon)
        .filter(|(_, island)| **island != usize::MAX && table[**island] == super::HEAD_ISLAND)
        .flat_map(|(polygon, _)| &polygon.corners)
        .map(|corner| {
            (
                corner.logical_vertex,
                model.uvs[corner.uv as usize] * SIZE as f32,
            )
        })
        .collect();
    let mut result = Vec::new();
    for (polygon, island) in model.polygons.iter().zip(&found.of_polygon) {
        if *island == usize::MAX {
            continue;
        }
        let points: Vec<Vec2> = polygon
            .corners
            .iter()
            .map(|corner| model.uvs[corner.uv as usize] * SIZE as f32)
            .collect();
        // The side of a polygon is the side of its middle.
        let middle = (points.iter().sum::<Vec2>() / points.len() as f32).max(Vec2::ZERO);
        let division = super::ISLANDS[table[*island]].1;
        let placement = &PLACEMENTS[division.placement(middle.x as u32, middle.y as u32) as usize];
        if placement.region.parent() == Some(Region::Head) {
            // A corner at the border of the island is at its vertex of the head island, so
            // no pixel between them is left out.
            let moved = polygon
                .corners
                .iter()
                .zip(&points)
                .map(|(corner, point)| {
                    head_points
                        .get(&corner.logical_vertex)
                        .copied()
                        .or_else(|| on_head(placement, *point))
                        .expect("a point of a part of the head")
                })
                .collect();
            let head = PLACEMENTS
                .iter()
                .find(|other| other.region == Region::Head && other.left == placement.left)
                .expect("both halves of the head");
            result.push((moved, head));
        }
        result.push((points, placement));
    }
    result
}

/// The paint of each program of the base, by the name of the program.
pub(super) fn paints(
    model: &BaseModel,
    found: &Islands,
    table: &[usize],
) -> BTreeMap<&'static str, Paint> {
    let places = places(model, found, table);
    let island = |index: usize| {
        table
            .iter()
            .position(|known| *known == index)
            .expect("each island of the table")
    };
    let programs = LAYERS[0].programs;
    let mut result = BTreeMap::new();
    for program in programs {
        let (first, last, rows) = band(programs, program);
        let (width, height) = program.region.size();
        let whole = first == 0 && last == height;
        // A model whose polygons are not the grids of `hm08` has no feature: a program
        // then fails, because it needs the regions of its features.
        let features = match program.region {
            Region::Lips => lips::mesh(model, found, island(lips::ISLAND)),
            Region::Lids => {
                eyes::mesh(model, found, island(eyes::RIGHT_ISLAND), false).and_then(|mut right| {
                    right.extend(eyes::mesh(
                        model,
                        found,
                        island(eyes::RIGHT_ISLAND + 1),
                        true,
                    )?);
                    Ok(right)
                })
            }
            Region::Head | Region::Hand | Region::Foot => {
                details::mesh(model, found, &island, program.region)
            }
            _ => Ok(RegionMesh::default()),
        };
        let mut mesh = features.unwrap_or_default();
        for (points, placement) in places.iter().filter(|(_, at)| at.region == program.region) {
            let canvas: Vec<Vec2> = points
                .iter()
                .map(|point| placement.canvas_point(*point))
                .collect();
            // The corners on the image and on the canvas. A cut polygon has new corners.
            let corners: Vec<(Vec2, Vec2)> = if whole {
                points.iter().copied().zip(canvas).collect()
            } else {
                between(&canvas, first as f32, last as f32)
                    .into_iter()
                    .map(|point| (placement.image_point(point), point))
                    .collect()
            };
            let count = corners.len();
            let image = |triangle: [usize; 3]| triangle.map(|corner| corners[corner].0.to_array());
            // A feature can have the two triangles of a quad along its other diagonal.
            let other = count == 4 && mesh.has(image([1, 2, 3])) && mesh.has(image([1, 3, 0]));
            for corner in 1..count.saturating_sub(1) {
                let triangle = [0, corner, corner + 1].map(|at| (at + usize::from(other)) % count);
                let [a, b, c] = triangle.map(|at| corners[at].1);
                if (b - a).perp_dot(c - a).abs() < 1e-6 {
                    continue;
                }
                mesh.push(
                    CHART,
                    image(triangle),
                    triangle.map(|at| {
                        let point = corners[at].1;
                        [
                            point.x / width as f32,
                            (point.y - program.top as f32) / rows as f32,
                        ]
                    }),
                );
            }
        }
        if let Some(paint) = Paint::of(mesh) {
            result.insert(program.name, paint);
        }
    }
    result
}

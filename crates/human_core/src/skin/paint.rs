//! What the programs of the skin paint through: for each run of a program a rectangle of
//! the skin image and a mesh on it. The mesh has each triangle of the body that shows the
//! program in the region `chart`: the place of a corner on the canvas of the chart is its
//! place on the canvas of the region, so the left side shows the mirror image. A program
//! that paints a band of a region gets its polygons cut at the borders of the band.
//! The features of a region (lips, eyelids, nostril, nails) are more regions of the mesh of
//! its base program.

use super::{
    BAND_OVERLAP, DIRT, Islands, PLACEMENTS, Placement, Program, Region, SIZE, STUBBLE, decal,
    details, eyes, layers, lips, mesh::RegionMesh, on_head,
};
use crate::{
    Vec2, Vec3,
    geometry::BaseModel,
    hair::{BeardChart, ScalpChart},
};
use std::collections::BTreeMap;

/// The region of a mesh that has each triangle of the program.
pub const CHART: &str = "chart";

/// The region of a mesh that has the scalp, on the canvas of the scalp chart. The middle of
/// the canvas is the crown, the forehead is up, and an edge is `SCALP_REACH` radians away.
pub const SCALP: &str = "scalp";
const SCALP_REACH: f32 = 2.6;

/// The scalp of a model on the skin image. It is empty for a model without the scalp chart.
fn scalp(model: &BaseModel, places: &[Place]) -> RegionMesh {
    let mut mesh = RegionMesh::default();
    let Some(chart) = ScalpChart::new(&model.logical_positions) else {
        return mesh;
    };
    for place in places.iter().filter(|p| p.placement.region == Region::Head) {
        let ray = |vertex: &u32| chart.ray(model.logical_positions[*vertex as usize]);
        let rays = place.vertices.iter().map(ray).collect::<Vec<_>>();
        if place.larger.is_some() || !ScalpChart::holds(&rays) {
            continue;
        }
        let canvas = |ray: Vec3| {
            let at = ScalpChart::disk(ray) * Vec2::new(1.0, -1.0);
            (at / (2.0 * SCALP_REACH) + Vec2::splat(0.5)).to_array()
        };
        for corner in 1..rays.len() - 1 {
            let triangle = [0, corner, corner + 1];
            mesh.push(
                SCALP,
                triangle.map(|at| place.points[at].to_array()),
                triangle.map(|at| canvas(rays[at])),
            );
        }
    }
    mesh
}

/// The region of a mesh that has the lower face and the neck, on the canvas of the chart of the
/// beards.
pub const BEARD: &str = "beard";

/// The skin of the beard on the skin image: on the head, on the larger island of the lips and
/// on the body. It is empty for a model of another topology.
fn beard(model: &BaseModel, places: &[Place]) -> RegionMesh {
    let mut mesh = RegionMesh::default();
    if ScalpChart::new(&model.logical_positions).is_none() {
        return mesh;
    }
    let chart = BeardChart::hm08();
    for place in places {
        let canvas = |vertex: &u32| Some(BeardChart::to_unit(chart.place(*vertex)?).to_array());
        let Some(canvas) = place
            .vertices
            .iter()
            .map(canvas)
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        for corner in 1..canvas.len() - 1 {
            let triangle = [0, corner, corner + 1];
            mesh.push(
                BEARD,
                triangle.map(|at| place.points[at].to_array()),
                triangle.map(|at| canvas[at]),
            );
        }
    }
    mesh
}

/// The side of the body that one run of a program paints. A layer that is painted for
/// each side has a run for the right side and a run for the left side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Both,
    Right,
    Left,
}

impl Side {
    /// Whether the run paints the left side of the body, or the right side.
    pub(super) fn shows(self, left: bool) -> bool {
        self == Self::Both || (self == Self::Left) == left
    }
}

/// The rectangle of the skin image that one run of a program paints, and its mesh.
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
    pub(crate) fn of(mut mesh: RegionMesh) -> Option<Self> {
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
/// the rows that it shares with the band after it. Programs of colour and programs of maps
/// have bands of their own.
pub fn band(programs: &[Program], program: &Program) -> (u32, u32, u32) {
    let bands: Vec<&Program> = programs
        .iter()
        .filter(|other| other.region == program.region && other.paints == program.paints)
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

/// One place of a polygon of the body in the skin image.
pub(super) struct Place {
    /// The corners, in pixels.
    pub(super) points: Vec<Vec2>,
    /// The vertex of the body of each corner.
    pub(super) vertices: Vec<u32>,
    /// The island of the table that has the place.
    pub(super) island: usize,
    /// The placement that shows there.
    pub(super) placement: &'static Placement,
    /// For the place in the head island of a polygon of a part of the head that has an
    /// island of its own: the corners and the placement of the polygon on that island.
    pub(super) larger: Option<(Vec<Vec2>, &'static Placement)>,
}

/// Each place of each polygon of the body in the skin image. A polygon of a part of the
/// head that has an island of its own has a second place in the head island, where a
/// proxy body has that part.
pub(super) fn places(model: &BaseModel, found: &Islands, table: &[usize]) -> Vec<Place> {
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
        let vertices: Vec<u32> = polygon.corners.iter().map(|c| c.logical_vertex).collect();
        let placement = super::placement_of(model, polygon, super::ISLANDS[table[*island]].1);
        if super::atlas::part(placement.region).is_some() {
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
            result.push(Place {
                points: moved,
                vertices: vertices.clone(),
                island: super::HEAD_ISLAND,
                placement: head,
                larger: Some((points.clone(), placement)),
            });
        }
        result.push(Place {
            points,
            vertices,
            island: table[*island],
            placement,
            larger: None,
        });
    }
    result
}

/// A pixel of the head island at the place of a part of the head that has an island of
/// its own. No program paints it: it shows the mean of the pixels of that island at the
/// same place of the body, so a proxy body has the same paint there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reduced {
    /// The index of the pixel in the skin image, in rows from the top.
    pub pixel: u32,
    /// The place of its centre on the larger island, in pixels of the skin image.
    pub from: Vec2,
    /// The number of pixels of the larger island along one pixel of the head island.
    pub zoom: u32,
    /// The placements of the larger island and of the head there, in `PLACEMENTS`: a
    /// direction of the relief turns from the one to the other.
    pub placements: (u8, u8),
}

/// The pixels of the head island at the places of the parts with an island of their own.
pub(super) fn reduced(places: &[Place]) -> Vec<Reduced> {
    let index = |placement: &Placement| {
        PLACEMENTS
            .iter()
            .position(|other| other == placement)
            .expect("a placement of the table") as u8
    };
    let mut result: BTreeMap<u32, Reduced> = BTreeMap::new();
    for place in places {
        let Some((larger, own)) = &place.larger else {
            continue;
        };
        let points = &place.points;
        for corner in 1..points.len() - 1 {
            let at = [0, corner, corner + 1];
            let [a, b, c] = at.map(|corner| points[corner]);
            let [la, lb, lc] = at.map(|corner| larger[corner]);
            let area = (b - a).perp_dot(c - a);
            if area == 0.0 {
                continue;
            }
            let zoom = ((lb - la).perp_dot(lc - la) / area).abs().sqrt().round() as u32;
            let low = a.min(b).min(c).floor().max(Vec2::ZERO);
            let high = a.max(b).max(c).ceil().min(Vec2::splat(SIZE as f32));
            for y in low.y as u32..high.y as u32 {
                for x in low.x as u32..high.x as u32 {
                    let point = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let weights = [(b, c), (c, a), (a, b)]
                        .map(|(from, to)| (to - from).perp_dot(point - from) / area);
                    if weights.iter().any(|weight| *weight < 0.0) {
                        continue;
                    }
                    result.entry(y * SIZE + x).or_insert(Reduced {
                        pixel: y * SIZE + x,
                        from: la * weights[0] + lb * weights[1] + lc * weights[2],
                        zoom: zoom.max(1),
                        placements: (index(own), index(place.placement)),
                    });
                }
            }
        }
    }
    result.into_values().collect()
}

/// The paint of each run of each program, by the name of the program and its side.
pub(super) fn paints(
    model: &BaseModel,
    found: &Islands,
    table: &[usize],
    places: &[Place],
) -> BTreeMap<(&'static str, Side), Paint> {
    let island = |index: usize| {
        table
            .iter()
            .position(|known| *known == index)
            .expect("each island of the table")
    };
    let mut result = BTreeMap::new();
    for (index, layer) in layers().enumerate() {
        if crate::makeup::around_eyes(layer) {
            continue;
        }
        let base = index == 0;
        let sides: &[Side] = if layer.each_side {
            &[Side::Right, Side::Left]
        } else {
            &[Side::Both]
        };
        for (program, side) in layer
            .programs
            .iter()
            .flat_map(|program| sides.iter().map(move |side| (program, *side)))
        {
            let (first, last, rows) = band(layer.programs, program);
            let (width, height) = program.region.size();
            let whole = first == 0 && last == height;
            // A model whose polygons are not the grids of `hm08` has no feature: a program
            // then fails, because it needs the regions of its features.
            let features = match program.region {
                // Dirt is on the nails and under them.
                Region::Hand if layer.name == DIRT => {
                    details::mesh(model, found, &island, program.region, side)
                }
                Region::Lips if base || crate::makeup::covers(layer) => {
                    lips::mesh(model, found, island(lips::ISLAND))
                }
                _ if !base => Ok(RegionMesh::default()),
                Region::Lids => eyes::mesh(model, found, island(eyes::RIGHT_ISLAND), false)
                    .and_then(|mut right| {
                        right.extend(eyes::mesh(
                            model,
                            found,
                            island(eyes::RIGHT_ISLAND + 1),
                            true,
                        )?);
                        Ok(right)
                    }),
                Region::Head | Region::Hand | Region::Foot => {
                    details::mesh(model, found, &island, program.region, side)
                }
                _ => Ok(RegionMesh::default()),
            };
            // The features on a plane of their own: the polygons of the program that
            // its band does not cut.
            let decals = decal::DECALS
                .iter()
                .find(|(name, _)| *name == program.name)
                .map(|(_, decals)| {
                    let own: Vec<(&Place, Vec<Vec2>)> = places
                        .iter()
                        .filter(|place| {
                            place.larger.is_none() && place.placement.region == program.region
                        })
                        .map(|place| {
                            let canvas: Vec<Vec2> = place
                                .points
                                .iter()
                                .map(|point| place.placement.canvas_point(*point))
                                .collect();
                            (place, canvas)
                        })
                        .filter(|(_, canvas)| {
                            let inside =
                                |point: &Vec2| point.y >= first as f32 && point.y <= last as f32;
                            canvas.iter().all(inside)
                        })
                        .collect();
                    decal::mesh(model, decals, &own, side)
                });
            let features = match decals {
                Some(decals) => features.and_then(|mut mesh| {
                    mesh.extend(decals?);
                    Ok(mesh)
                }),
                None => features,
            };
            let mut mesh = features.unwrap_or_default();
            // The hair and the beard have charts of their own. For a model without them the
            // program gets the chart of the region, and paints nothing there.
            let own_chart = match layer.name {
                crate::hair::SCALP => scalp(model, places),
                STUBBLE => beard(model, places),
                _ => RegionMesh::default(),
            };
            let on_region = own_chart.corners.is_empty();
            mesh.extend(own_chart);
            // Each polygon that shows the program: its corners on the image, and on the
            // canvas of the region.
            let mut shown: Vec<(&[Vec2], Vec<Vec2>, &Placement)> = Vec::new();
            for place in places.iter().filter(|place| {
                on_region
                    && place.placement.region == program.region
                    && side.shows(place.placement.left)
            }) {
                let canvas = |points: &[Vec2]| -> Vec<Vec2> {
                    points
                        .iter()
                        .map(|point| place.placement.canvas_point(*point))
                        .collect()
                };
                match &place.larger {
                    None => shown.push((&place.points, canvas(&place.points), place.placement)),
                    // At the place on the head of a part with an island of its own, the base
                    // paints the shades that the painter carries over to that island. A layer
                    // shows its paint on that island itself, unless it has a program for it.
                    Some((larger, own)) => {
                        shown.push((&place.points, canvas(&place.points), place.placement));
                        if !base
                            && !layer
                                .programs
                                .iter()
                                .any(|other| other.region == own.region)
                        {
                            shown.push((larger, canvas(&place.points), place.placement));
                        }
                    }
                }
            }
            for (points, canvas, placement) in shown {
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
                let image =
                    |triangle: [usize; 3]| triangle.map(|corner| corners[corner].0.to_array());
                // A feature can have the two triangles of a quad along its other diagonal.
                let other = count == 4 && mesh.has(image([1, 2, 3])) && mesh.has(image([1, 3, 0]));
                for corner in 1..count.saturating_sub(1) {
                    let triangle =
                        [0, corner, corner + 1].map(|at| (at + usize::from(other)) % count);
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
                result.insert((program.name, side), paint);
            }
        }
    }
    result
}

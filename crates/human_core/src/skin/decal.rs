//! Features that a program paints on a flat canvas around one place of the body: a
//! region with the polygons around that place, each corner at its place on the plane
//! that touches the body there. The canvas has a fixed size on the body, in meters, so
//! the paint keeps its shape and size where the texture layout stretches the skin.

use super::{
    mesh::RegionMesh,
    paint::{Place, Side},
};
use crate::{Vec2, Vec3, geometry::BaseModel};
use std::collections::BTreeSet;

/// One feature: the name of its region, its middle on the canvas of the right side of
/// its region, in pixels, and the distance on the body from the middle of its canvas to
/// an edge, in meters. The left side has the mirror image. A feature `on_centre` is on
/// the centre line of the body: the middle of its canvas is on that line, and its x axis
/// goes straight across the body, so the halves of the two sides meet on the line.
pub(super) struct Decal {
    pub(super) name: &'static str,
    pub(super) at: Vec2,
    pub(super) reach: f32,
    pub(super) on_centre: bool,
}

const AREOLA: Decal = Decal {
    name: "areola",
    at: Vec2::new(651.0, 568.0),
    reach: 0.0402,
    on_centre: false,
};
const ELBOW: Decal = Decal {
    name: "elbow",
    at: Vec2::new(240.0, 211.0),
    reach: 0.0569,
    on_centre: false,
};
const NAVEL: Decal = Decal {
    name: "navel",
    at: Vec2::new(763.0, 845.0),
    reach: 0.02,
    on_centre: true,
};
const KNEE: Decal = Decal {
    name: "knee",
    at: Vec2::new(506.0, 1372.0),
    reach: 0.0689,
    on_centre: false,
};

/// The features of each program, by the name of the program. A layer over the base
/// paints on the canvas of a feature of the base through a region of the same name.
pub(super) const DECALS: &[(&str, &[Decal])] = &[
    ("torso", &[AREOLA, ELBOW, NAVEL]),
    ("legs", &[KNEE]),
    ("blush_body", &[ELBOW, KNEE]),
    ("dirt_body", &[ELBOW, KNEE]),
];

/// The weights of a point in a triangle.
fn weights([a, b, c]: [Vec2; 3], point: Vec2) -> Option<[f32; 3]> {
    let area = (b - a).perp_dot(c - a);
    if area == 0.0 {
        return None;
    }
    Some([(b, c), (c, a), (a, b)].map(|(from, to)| (to - from).perp_dot(point - from) / area))
}

/// The mesh of the features of one program, with its corners in pixels of the skin
/// image. `places` are the places of the polygons that show the program, with the
/// canvas place of each corner; a polygon that the band of the program cuts is not
/// among them.
pub(super) fn mesh(
    model: &BaseModel,
    decals: &[Decal],
    places: &[(&Place, Vec<Vec2>)],
    side: Side,
) -> Result<RegionMesh, String> {
    let position = |vertex: u32| model.logical_positions[vertex as usize];
    let mut mesh = RegionMesh::default();
    for decal in decals {
        for left in [false, true] {
            if !side.shows(left) {
                continue;
            }
            let side: Vec<&(&Place, Vec<Vec2>)> = places
                .iter()
                .filter(|(place, _)| place.placement.left == left)
                .collect();
            // The polygon that has the middle of the feature, and the frame of the plane
            // there: the place of the middle on the body, and the directions on the body
            // of the x axis and of the y axis of the canvas of the region.
            let found = side
                .iter()
                .enumerate()
                .find_map(|(index, (place, canvas))| {
                    (1..canvas.len() - 1).find_map(|corner| {
                        let at = [0, corner, corner + 1];
                        let flat = at.map(|corner| canvas[corner]);
                        let weights =
                            weights(flat, decal.at).filter(|w| w.iter().all(|w| *w >= 0.0))?;
                        let body = at.map(|corner| position(place.vertices[corner]));
                        let middle =
                            body[0] * weights[0] + body[1] * weights[1] + body[2] * weights[2];
                        let (e1, e2) = (flat[1] - flat[0], flat[2] - flat[0]);
                        let (b1, b2) = (body[1] - body[0], body[2] - body[0]);
                        let det = e1.perp_dot(e2);
                        let along = (b1 * e2.y - b2 * e1.y) / det;
                        let down = (b2 * e1.x - b1 * e2.x) / det;
                        Some((index, middle, along, down))
                    })
                });
            let Some((first, mut middle, mut along, down)) = found else {
                return Err(format!("no polygon has the middle of {}", decal.name));
            };
            if decal.on_centre {
                middle.x = 0.0;
                along = Vec3::X * along.x.signum();
            }
            let along = along.normalize_or_zero();
            let down = (down - along * down.dot(along)).normalize_or_zero();
            let out = along.cross(down);
            if along == Vec3::ZERO || down == Vec3::ZERO {
                return Err(format!(
                    "the body is not flat at the middle of {}",
                    decal.name
                ));
            }
            let local = |vertex: u32| {
                let from = position(vertex) - middle;
                Vec2::new(from.dot(along), from.dot(down)) / (2.0 * decal.reach) + Vec2::splat(0.5)
            };
            // The polygons around the first one that are on the canvas and do not face away
            // from the plane, over shared edges: the region ends where the body turns away.
            let normal = |place: &Place| {
                let [a, b, c] = [0, 1, 2].map(|corner| position(place.vertices[corner]));
                (b - a).cross(c - a).normalize_or_zero()
            };
            let way = out * normal(side[first].0).dot(out).signum();
            let fits = |index: usize| {
                let (place, _) = side[index];
                let on_canvas = place.vertices.iter().all(|vertex| {
                    let at = local(*vertex);
                    (0.0..=1.0).contains(&at.x) && (0.0..=1.0).contains(&at.y)
                });
                on_canvas && normal(place).dot(way) > 0.0
            };
            // An edge is two vertices of the body, so the region goes on over a seam of the
            // texture layout.
            let edges = |index: usize| {
                let vertices = &side[index].0.vertices;
                (0..vertices.len()).map(move |corner| {
                    let (a, b) = (vertices[corner], vertices[(corner + 1) % vertices.len()]);
                    (a.min(b), a.max(b))
                })
            };
            let mut taken = BTreeSet::from([first]);
            let mut border: BTreeSet<(u32, u32)> = edges(first).collect();
            loop {
                let next: Vec<usize> = (0..side.len())
                    .filter(|index| !taken.contains(index))
                    .filter(|index| edges(*index).any(|edge| border.contains(&edge)))
                    .filter(|index| fits(*index))
                    .collect();
                if next.is_empty() {
                    break;
                }
                for index in next {
                    taken.insert(index);
                    border.extend(edges(index));
                }
            }
            for index in taken {
                let (place, _) = side[index];
                for corner in 1..place.points.len() - 1 {
                    let at = [0, corner, corner + 1];
                    mesh.push(
                        decal.name,
                        at.map(|corner| place.points[corner].to_array()),
                        at.map(|corner| local(place.vertices[corner]).to_array()),
                    );
                }
            }
        }
    }
    Ok(mesh)
}

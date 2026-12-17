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
/// its region, in pixels, the direction on that canvas of the x axis of its own canvas,
/// and the distances on the body from the middle of its canvas to the edges along x and
/// along y, in meters. The left side has the mirror image.
pub(super) struct Decal {
    pub(super) name: &'static str,
    pub(super) at: Vec2,
    pub(super) toward: Vec2,
    pub(super) reach: Vec2,
}

/// A feature with a square canvas whose axes are those of the canvas of its region.
const fn square(name: &'static str, x: f32, y: f32, reach: f32) -> Decal {
    Decal {
        name,
        at: Vec2::new(x, y),
        toward: Vec2::X,
        reach: Vec2::splat(reach),
    }
}

/// The back of a finger: its middle joint, with the x axis toward the tip. The canvas has
/// the last joint, and the knuckle of the hand.
const fn finger(name: &'static str, x: f32, y: f32, tip_x: f32, tip_y: f32) -> Decal {
    Decal {
        name,
        at: Vec2::new(x, y),
        toward: Vec2::new(tip_x, tip_y),
        reach: Vec2::new(0.0538, 0.0202),
    }
}

const AREOLA: Decal = square("areola", 651.0, 568.0, 0.0402);
const ELBOW: Decal = square("elbow", 240.0, 211.0, 0.0569);
const NAVEL: Decal = square("navel", 763.0, 845.0, 0.02);
const KNEE: Decal = square("knee", 506.0, 1372.0, 0.0517);
/// The middle joints are 38 pixels from the middles of the nails, away from the tips.
const FINGERS: [Decal; 5] = [
    finger("little_finger", 137.85, 234.59, -0.99597, 0.08964),
    finger("ring_finger", 149.08, 303.68, -0.97572, 0.21904),
    finger("middle_finger", 203.49, 340.75, -0.69708, 0.717),
    finger("index_finger", 285.1, 327.05, 0.04994, 0.99875),
    finger("thumb", 354.4, 249.77, 0.19996, 0.9798),
];

/// The features of each program, by the name of the program. A layer over the base
/// paints on the canvas of a feature of the base through a region of the same name.
pub(super) const DECALS: &[(&str, &[Decal])] = &[
    ("torso", &[AREOLA, ELBOW, NAVEL]),
    ("legs", &[KNEE]),
    ("blush_body", &[ELBOW, KNEE]),
    ("hand", &FINGERS),
    ("blush_hand", &FINGERS),
    ("age_hand", &FINGERS),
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
    features: &RegionMesh,
) -> Result<RegionMesh, String> {
    let position = |vertex: u32| model.logical_positions[vertex as usize];
    let mut mesh = RegionMesh::default();
    for decal in decals {
        for left in [false, true] {
            if side != Side::Both && (side == Side::Left) != left {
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
                        let x = (b1 * e2.y - b2 * e1.y) / det;
                        let y = (b2 * e1.x - b1 * e2.x) / det;
                        let toward = decal.toward;
                        let along = x * toward.x + y * toward.y;
                        let down = y * toward.x - x * toward.y;
                        Some((index, middle, along, down))
                    })
                });
            let Some((first, middle, along, down)) = found else {
                return Err(format!("no polygon has the middle of {}", decal.name));
            };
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
            // The polygons around the first one that are on the canvas and face the same
            // way, over shared edges.
            let fits = |index: usize| {
                let (place, _) = side[index];
                let on_canvas = place.vertices.iter().all(|vertex| {
                    let at = local(*vertex);
                    (0.0..=1.0).contains(&at.x) && (0.0..=1.0).contains(&at.y)
                });
                let [a, b, c] = [0, 1, 2].map(|corner| position(place.vertices[corner]));
                let facing = (b - a).cross(c - a).normalize_or_zero().dot(out).abs();
                on_canvas && facing > 0.5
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
                let count = place.points.len();
                let image = |at: [usize; 3]| at.map(|corner| place.points[corner].to_array());
                // A feature can have the two triangles of a quad along its other diagonal.
                let other =
                    count == 4 && features.has(image([1, 2, 3])) && features.has(image([1, 3, 0]));
                for corner in 1..count - 1 {
                    let at = [0, corner, corner + 1].map(|at| (at + usize::from(other)) % count);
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

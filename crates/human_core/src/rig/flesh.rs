//! The normals of the skin that the joints of a face move.
use super::Influence;
use crate::{Vec3, geometry::RenderGeometry};
use glam::Mat4;
use std::collections::HashMap;

/// Skinning turns the normal of a vertex with its joints. The joints of the face move more than they turn:
/// a cheek that a smile lifts would keep the light of a flat one, and a fold would have no shade. This
/// takes the normals of such skin from the triangles of the posed surface.
#[derive(Clone, Debug)]
pub struct FleshNormals {
    /// The triangles around the skin, as render vertices and as points of the surface. The copies of a vertex
    /// at a seam of the texture are one point.
    triangles: Vec<([u32; 3], [u32; 3])>,
    /// The render vertices and their points.
    vertices: Vec<(u32, u32)>,
    /// What the exact normal at rest has besides the mean of the triangles, for each point.
    rest: Vec<Vec3>,
}

impl FleshNormals {
    /// `moves` tells whether a bone moves flesh. `None` for a surface without such bones.
    pub fn new(
        geometry: &RenderGeometry,
        weights: &[Vec<Influence>],
        moves: impl Fn(u32) -> bool,
    ) -> Option<Self> {
        /// A smaller share does not change the light.
        const LEAST: f32 = 0.01;
        let count = geometry.positions.len();
        if weights.len() != count || geometry.render_to_logical.len() != count {
            return None;
        }
        let mut points: HashMap<u32, u32> = HashMap::new();
        let mut vertices = Vec::new();
        for (vertex, own) in weights.iter().enumerate() {
            let share: f32 = own.iter().filter(|i| moves(i.bone)).map(|i| i.weight).sum();
            if share > LEAST {
                let next = points.len() as u32;
                let point = points.entry(geometry.render_to_logical[vertex]);
                vertices.push((vertex as u32, *point.or_insert(next)));
            }
        }
        if vertices.is_empty() {
            return None;
        }
        // A corner outside the skin adds to nothing.
        let outside = points.len() as u32;
        let triangles = geometry
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|triangle| {
                let corners = triangle.map(|i| {
                    let point = points.get(&geometry.render_to_logical[i as usize]);
                    point.copied().unwrap_or(outside)
                });
                corners
                    .iter()
                    .any(|i| *i != outside)
                    .then_some((*triangle, corners))
            })
            .collect();
        let mut flesh = Self {
            triangles,
            vertices,
            rest: vec![Vec3::ZERO; points.len()],
        };
        let means = flesh.means(&geometry.positions);
        for &(vertex, point) in &flesh.vertices {
            flesh.rest[point as usize] = geometry.normals[vertex as usize] - means[point as usize];
        }
        Some(flesh)
    }

    /// The mean normal of the triangles around each point.
    fn means(&self, positions: &[Vec3]) -> Vec<Vec3> {
        let mut sums = vec![Vec3::ZERO; self.rest.len() + 1];
        for (triangle, corners) in &self.triangles {
            let [a, b, c] = triangle.map(|i| positions[i as usize]);
            let normal = (b - a).cross(c - a);
            for corner in corners {
                sums[*corner as usize] += normal;
            }
        }
        sums.iter().map(|sum| sum.normalize_or_zero()).collect()
    }

    /// Replace the normals of the flesh on a posed surface. `head` is the skinning matrix of the head.
    pub fn apply(&self, positions: &[Vec3], head: Mat4, normals: &mut [Vec3]) {
        let means = self.means(positions);
        for &(vertex, point) in &self.vertices {
            let point = point as usize;
            let normal = means[point] + head.transform_vector3(self.rest[point]);
            let own = &mut normals[vertex as usize];
            *own = normal.normalize_or(*own);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec2;

    /// A sheet of 5 by 5 vertices. Its middle vertex has two copies, as at a seam of a texture.
    fn sheet() -> RenderGeometry {
        let at = |i: u32| Vec3::new((i % 5) as f32, (i / 5) as f32, 0.);
        let mut indices = Vec::new();
        for i in (0..20).filter(|i| i % 5 < 4) {
            indices.extend([i, i + 1, i + 6, i, i + 6, i + 5]);
        }
        // The triangles right of the middle use the copy.
        for triangle in indices.as_chunks_mut::<3>().0 {
            if triangle.iter().any(|i| i % 5 > 2) {
                triangle
                    .iter_mut()
                    .filter(|i| **i == 12)
                    .for_each(|i| *i = 25);
            }
        }
        RenderGeometry {
            positions: (0..25).map(at).chain([at(12)]).collect(),
            normals: vec![Vec3::Z; 26],
            uvs: vec![Vec2::ZERO; 26],
            indices,
            coarse: Vec::new(),
            render_to_logical: (0..25).chain([12]).collect(),
        }
    }

    #[test]
    fn lifted_flesh_gets_the_normals_of_its_shape_and_the_rest_keeps_its_own() {
        let mut sheet = sheet();
        // A painter's normal that differs from the triangles stays at rest and in a turn of the head.
        let tilted = Vec3::new(0.1, 0., 1.).normalize();
        for copy in [12, 25] {
            sheet.normals[copy] = tilted;
        }
        let moved = [6, 7, 8, 11, 12, 13, 16, 17, 18, 25];
        let weights: Vec<Vec<Influence>> = (0..26)
            .map(|i| {
                let share = if moved.contains(&i) { 1. } else { 0. };
                [(0, 1. - share), (1, share)]
                    .map(|(bone, weight)| Influence { bone, weight })
                    .into()
            })
            .collect();
        let flesh = FleshNormals::new(&sheet, &weights, |bone| bone == 1).unwrap();
        assert!(FleshNormals::new(&sheet, &weights, |bone| bone == 2).is_none());
        let turn = Mat4::from_rotation_y(0.5);
        let turned: Vec<Vec3> = sheet
            .positions
            .iter()
            .map(|p| turn.transform_point3(*p))
            .collect();
        let mut normals = vec![Vec3::X; 26];
        flesh.apply(&turned, turn, &mut normals);
        assert!(normals[12].distance(turn.transform_vector3(tilted)) < 1e-5);
        assert_eq!(normals[0], Vec3::X);
        // The middle rises: the skin beside it leans away, and both copies agree.
        let mut lifted = sheet.positions.clone();
        for copy in [12, 25] {
            lifted[copy].z = 1.;
        }
        flesh.apply(&lifted, Mat4::IDENTITY, &mut normals);
        assert!(normals[11].x < -0.2 && normals[13].x > 0.2);
        assert_eq!(normals[12], normals[25]);
        assert_eq!(normals[24], Vec3::X);
    }
}

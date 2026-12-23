//! The refined surface on small meshes with known shapes.
use human_core::{
    AssetId, ContentDigest, Vec2, Vec3,
    geometry::{BaseModel, Corner, Polygon},
    refine::Subdivision,
    rig::Influence,
};
use std::collections::BTreeMap;

/// Each corner is a vertex and a texture coordinate.
fn mesh(positions: &[Vec3], uvs: &[Vec2], faces: &[&[(u32, u32)]]) -> BaseModel {
    BaseModel {
        id: AssetId::new("test.core/models/mesh").unwrap(),
        digest: ContentDigest::of(b"mesh"),
        logical_positions: positions.to_vec(),
        uvs: uvs.to_vec(),
        polygons: faces
            .iter()
            .map(|corners| Polygon {
                corners: corners
                    .iter()
                    .map(|(logical_vertex, uv)| Corner {
                        logical_vertex: *logical_vertex,
                        uv: *uv,
                    })
                    .collect(),
                group: "body".into(),
            })
            .collect(),
        groups: BTreeMap::new(),
        visible_body_vertices: Vec::new(),
    }
}

/// A sheet of `n` by `n` quads that faces +Z, with one vertex before it that nothing uses.
fn sheet(n: u32, height: impl Fn(f32, f32) -> f32) -> BaseModel {
    let mut positions = vec![Vec3::splat(9.0)];
    let mut uvs = vec![Vec2::ZERO];
    for y in 0..=n {
        for x in 0..=n {
            let (x, y) = (x as f32 / n as f32, y as f32 / n as f32);
            positions.push(Vec3::new(x, y, height(x, y)));
            uvs.push(Vec2::new(x, 1.0 - y));
        }
    }
    let at = |x: u32, y: u32| 1 + y * (n + 1) + x;
    let quads: Vec<Vec<(u32, u32)>> = (0..n * n)
        .map(|i| {
            let (x, y) = (i % n, i / n);
            [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)]
                .map(|v| (v, v))
                .to_vec()
        })
        .collect();
    let faces: Vec<&[(u32, u32)]> = quads.iter().map(Vec::as_slice).collect();
    mesh(&positions, &uvs, &faces)
}

/// A closed body with corners of three, four and five edges and two triangles, with a texture
/// seam along one edge.
fn lump() -> BaseModel {
    let positions = [
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        [-1.0, 1.0, 1.0],
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [0.2, 0.1, 1.6],
    ]
    .map(Vec3::from);
    let uvs: Vec<Vec2> = (0..11)
        .map(|i| Vec2::new(i as f32, (i * i) as f32) * 0.05)
        .collect();
    mesh(
        &positions,
        &uvs,
        &[
            // The front has a tip: two triangles and two halves of a quad each side of it.
            &[(0, 0), (1, 1), (8, 8)],
            &[(1, 1), (2, 2), (8, 8)],
            &[(2, 2), (3, 3), (0, 0), (8, 8)],
            // The two texture coordinates 9 and 10 split the edge from 1 to 2.
            &[(1, 9), (5, 5), (6, 6), (2, 10)],
            &[(5, 5), (4, 4), (7, 7), (6, 6)],
            &[(4, 4), (0, 0), (3, 3), (7, 7)],
            &[(3, 3), (2, 2), (6, 6), (7, 7)],
            &[(4, 4), (5, 5), (1, 1), (0, 0)],
        ],
    )
}

#[test]
fn a_flat_sheet_stays_flat_and_keeps_its_border() {
    let model = sheet(4, |_, _| 0.0);
    for level in [1, 2] {
        let finer = Subdivision::new(&model, &[]).level(level).unwrap().unwrap();
        let surface = finer.surface(&model.logical_positions).unwrap();
        let steps = 4 << level;
        assert_eq!(surface.positions.len(), (steps + 1) * (steps + 1));
        assert_eq!(surface.indices.len(), steps * steps * 6);
        assert_eq!(surface.coarse.len(), 4 * 4 * 6);
        for ((point, normal), uv) in surface
            .positions
            .iter()
            .zip(&surface.normals)
            .zip(&surface.uvs)
        {
            assert!(
                point.z.abs() < 1e-6 && (*normal - Vec3::Z).length() < 1e-4,
                "{point} {normal}"
            );
            // The settled surface has the corners of the sheet, and its texture does not slide.
            assert!((0.0 - 1e-5..=1.0 + 1e-5).contains(&point.x));
            assert!((point.truncate() - Vec2::new(uv.x, 1.0 - uv.y)).length() < 0.02);
        }
        let corner = |x: f32, y: f32| {
            let near = |p: &&Vec3| (**p - Vec3::new(x, y, 0.0)).length() < 1e-6;
            surface.positions.iter().find(near).is_some()
        };
        assert!(corner(0.0, 0.0) && corner(1.0, 0.0) && corner(1.0, 1.0) && corner(0.0, 1.0));
        // The unused vertex is not drawn, and the IDs of the others stay.
        assert!(!surface.render_to_logical.contains(&0));
        assert_eq!(surface.render_to_logical[..25], (1..26).collect::<Vec<_>>());
    }
}

#[test]
fn each_level_has_points_of_the_same_smooth_surface() {
    for model in [lump(), sheet(5, |x, y| (x * 3.0).sin() * 0.2 + y * y * 0.3)] {
        let subdivision = Subdivision::new(&model, &[]);
        let [one, two] = [1, 2].map(|level| {
            let finer = subdivision.level(level).unwrap().unwrap();
            finer.surface(&model.logical_positions).unwrap()
        });
        // A vertex of the first level is a vertex of the second one: a limit position does not
        // depend on the number of steps before it.
        for (point, normal) in one.positions.iter().zip(&one.normals) {
            let nearest = (0..two.positions.len())
                .min_by(|a, b| {
                    let away = |i: &usize| two.positions[*i].distance_squared(*point);
                    away(a).total_cmp(&away(b))
                })
                .unwrap();
            assert!(two.positions[nearest].distance(*point) < 1e-5, "{point}");
            assert!(
                two.normals[nearest].dot(*normal) > 0.9999,
                "{point} {normal}"
            );
        }
        // Each triangle faces the same way as the normals at its corners.
        for triangle in two.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| two.positions[i as usize]);
            let front = (b - a).cross(c - a).normalize();
            for index in triangle {
                assert!(front.dot(two.normals[*index as usize]) > 0.5);
            }
        }
        // The surface meets the logical vertices again.
        for (index, point) in one.positions.iter().enumerate() {
            let vertex = one.render_to_logical[index] as usize;
            if let Some(own) = model.logical_positions.get(vertex) {
                assert!(own.distance(*point) < 0.12, "{vertex}: {own} {point}");
            }
        }
    }
}

#[test]
fn a_texture_seam_splits_vertices_but_not_the_surface() {
    let model = lump();
    let finer = Subdivision::new(&model, &[]).level(1).unwrap().unwrap();
    let surface = finer.surface(&model.logical_positions).unwrap();
    let mut known: BTreeMap<u32, usize> = BTreeMap::new();
    let mut splits = 0;
    for (index, vertex) in surface.render_to_logical.iter().enumerate() {
        let first = *known.entry(*vertex).or_insert(index);
        if first != index {
            splits += 1;
            assert_eq!(surface.positions[first], surface.positions[index]);
            assert_eq!(surface.normals[first], surface.normals[index]);
            assert_ne!(surface.uvs[first], surface.uvs[index]);
        }
    }
    // Both ends of the split edge and its middle, and the middles of the two edges that the
    // seam opens at one end.
    assert_eq!(splits, 5);
    // 9 vertices, 15 edges and 8 faces.
    assert_eq!(known.len(), 32);
    assert_eq!(finer.logical_vertices(), 32);
    assert_eq!(
        surface
            .uvs
            .iter()
            .filter(|uv| **uv == (model.uvs[9] + model.uvs[10]) * 0.5)
            .count(),
        1
    );
    // The coarse triangles are the polygons on the first vertices.
    let coarse = surface.unrefined();
    assert_eq!(coarse.positions.len(), 11);
    assert_eq!(coarse.indices.len(), (2 + 6 * 2) * 3);
}

#[test]
fn influences_are_smooth_whole_and_exact_where_asked() {
    let model = sheet(4, |_, _| 0.0);
    let weights: Vec<Vec<Influence>> = model
        .logical_positions
        .iter()
        .map(|p| {
            let share = if p.x > 0.4 { 1.0 } else { 0.0 };
            let list = [(3, share), (5, 1.0 - share)];
            let known = list.into_iter().filter(|(_, weight)| *weight > 0.0);
            known
                .map(|(bone, weight)| Influence { bone, weight })
                .collect()
        })
        .collect();
    let finer = Subdivision::new(&model, &[]).level(1).unwrap().unwrap();
    let surface = finer.surface(&model.logical_positions).unwrap();
    let share = |list: &[Influence]| list.iter().find(|i| i.bone == 3).map_or(0.0, |i| i.weight);
    let smooth = finer.influences(&weights, |_| false).unwrap();
    let exact = finer.influences(&weights, |_| true).unwrap();
    assert_eq!(smooth.len(), surface.positions.len());
    for ((smooth, exact), point) in smooth.iter().zip(&exact).zip(&surface.positions) {
        for list in [smooth, exact] {
            assert!((list.iter().map(|i| i.weight).sum::<f32>() - 1.0).abs() < 1e-6);
        }
        let straight = ((point.x - 0.25) * 4.0).clamp(0.0, 1.0);
        assert!((share(exact) - straight).abs() < 0.05, "{point}");
        assert!((share(smooth) - straight).abs() < 0.2, "{point}");
    }
    // The corner of the step is round only in the smooth weights.
    let at = |x: f32| {
        surface
            .positions
            .iter()
            .position(|p| (p.x - x).abs() < 1e-3)
            .unwrap()
    };
    assert!(share(&smooth[at(0.25)]) > 0.1 && share(&exact[at(0.25)]) == 0.0);
}

#[test]
fn a_mask_hides_whole_polygons_at_each_level() {
    let model = sheet(3, |_, _| 0.0);
    let finer = Subdivision::new(&model, &[]).level(1).unwrap().unwrap();
    let mut surface = finer.surface(&model.logical_positions).unwrap();
    let whole = surface.clone();
    // The left column of quads, and one vertex more.
    let masked: Vec<bool> = model
        .logical_positions
        .iter()
        .map(|p| p.x < 0.4 || (p.x < 0.7 && p.y < 0.1))
        .collect();
    let hidden = finer.mask(&mut surface, &masked).unwrap();
    assert_eq!(hidden.len(), 3 * 4 * 6);
    assert_eq!(surface.indices.len(), 6 * 4 * 6);
    assert_eq!(surface.coarse.len(), 6 * 6);
    assert!(hidden.iter().all(|i| whole.positions[*i as usize].x < 0.34));
    assert_eq!(surface.positions, whole.positions);
    // A second mask would not know its polygons any more.
    assert!(finer.mask(&mut surface, &masked).is_err());
}

#[test]
fn a_level_that_does_not_exist_and_a_broken_polygon_are_errors() {
    let model = sheet(1, |_, _| 0.0);
    let subdivision = Subdivision::new(&model, &[]);
    assert!(subdivision.level(0).unwrap().is_none());
    assert!(subdivision.level(3).is_err());
    let finer = subdivision.level(1).unwrap().unwrap();
    assert!(finer.surface(&model.logical_positions[1..]).is_err());
    let mut twice = model;
    twice.polygons[0].corners[1] = twice.polygons[0].corners[0];
    assert!(Subdivision::new(&twice, &[]).level(1).is_err());
}

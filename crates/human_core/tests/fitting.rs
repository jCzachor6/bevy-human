use human_core::{
    AssetId, ContentDigest, Vec2, Vec3,
    attachment::*,
    deform::RenderSurface,
    geometry::{BaseModel, RenderGeometry},
    recipe::AttachmentSlot,
};
use std::collections::BTreeMap;

fn binding(vertices: [u32; 3], weights: [f32; 3], offset: Vec3) -> AffineBinding {
    AffineBinding {
        vertices,
        weights,
        offset,
    }
}

#[test]
fn affine_scale_and_translation_work_for_single_and_negative_references() {
    let body = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 3.0, 4.0),
        Vec3::new(0.0, 3.0, 0.0),
    ];
    assert_eq!(
        binding([1, 999, 999], [1.0, 0.0, 0.0], Vec3::ZERO)
            .evaluate(&body, Vec3::ONE)
            .unwrap(),
        body[1]
    );
    let affine = binding([0, 1, 2], [-0.5, 1.0, 0.49999], Vec3::new(0.1, 0.2, 0.3));
    let p = affine.evaluate(&body, Vec3::new(2.0, 3.0, 4.0)).unwrap();
    assert!((p - Vec3::new(2.20002, 5.100015, 5.20004)).length() < 2e-6);
    let translation = Vec3::new(-8.0, 2.3, 5.0);
    let moved = body.map(|p| p + translation);
    assert!(
        (affine.evaluate(&moved, Vec3::new(2.0, 3.0, 4.0)).unwrap() - p - translation).length()
            < 2e-6
    );
    assert!(
        binding([0, 1, 2], [0.2; 3], Vec3::ZERO)
            .evaluate(&body, Vec3::ONE)
            .is_err()
    );

    let digest = ContentDigest::of(b"fit base");
    let id: AssetId = "test.core/clothes/triangle".parse().unwrap();
    let references = (0..3)
        .map(|i| binding([i; 3], [1.0, 0.0, 0.0], Vec3::splat(0.1)))
        .collect();
    let definition = AttachmentDefinition {
        id: id.clone(),
        base_digest: digest,
        slot: AttachmentSlot::Clothes,
        mesh: BaseModel {
            id,
            digest,
            logical_positions: vec![Vec3::ZERO; 3],
            uvs: Vec::new(),
            polygons: Vec::new(),
            groups: BTreeMap::new(),
            visible_body_vertices: vec![0, 1, 2],
        },
        render: RenderSurface {
            render_to_logical: vec![0, 1, 2, 0],
            uvs: vec![Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE],
            indices: vec![0, 1, 2, 3, 1, 2],
            ..Default::default()
        },
        bindings: references,
        scale: [
            Some(AxisScale {
                vertices: [0, 1],
                source_distance_meters: 1.0,
            }),
            None,
            Some(AxisScale {
                vertices: [0, 1],
                source_distance_meters: 2.0,
            }),
        ],
        delete_vertices: Vec::new(),
        z_depth: 0,
        material: "test.core/materials/plain".parse().unwrap(),
        cloth: None,
        subdivision: 0,
    };
    let fitted = definition.fit(&body, digest).unwrap();
    assert!((fitted.positions[0] - Vec3::new(0.2, 0.1, 0.2)).length() < 1e-6);
    assert_eq!(fitted.positions[0], fitted.positions[3]);
    assert_eq!(fitted.normals[0], fitted.normals[3]);
    assert!(
        definition
            .fit(&body, ContentDigest::of(b"different base"))
            .is_err()
    );
    let mut invalid = definition;
    invalid.scale[0].as_mut().unwrap().source_distance_meters = 0.0;
    assert!(invalid.fit(&body, digest).is_err());
}

#[test]
fn cloth_needs_a_weight_for_each_vertex_and_a_real_fabric() {
    let cloth = Cloth {
        free: vec![0.0, 0.5, 1.0],
        fabric: Fabric::WOOL,
    };
    assert!(cloth.validate(3).is_ok() && cloth.moves());
    assert!(cloth.validate(4).is_err());
    for free in [-0.1, 1.1, f32::NAN] {
        let mut wrong = cloth.clone();
        wrong.free[1] = free;
        assert!(wrong.validate(3).is_err(), "{free}");
    }
    let mut paper = cloth.clone();
    paper.fabric.thickness = 0.0;
    assert!(paper.validate(3).is_err());
    let mut pinned = cloth;
    pinned.free.fill(0.0);
    assert!(pinned.validate(3).is_ok() && !pinned.moves());
}

fn geometry() -> RenderGeometry {
    RenderGeometry {
        indices: vec![0, 1, 2, 3, 4, 5],
        render_to_logical: vec![0, 1, 2, 3, 4, 5],
        ..Default::default()
    }
}

#[test]
fn conservative_body_masks_leave_partial_and_unrelated_triangles_visible() {
    let mut surface = geometry();
    let hidden = mask_body(&mut surface, &[true, true, true, false, true, true], None).unwrap();
    assert_eq!(hidden, [0, 1, 2]);
    assert_eq!(surface.indices, [3, 4, 5]);
    let mut surface = geometry();
    assert!(
        mask_body(
            &mut surface,
            &[true, false, true, false, false, false],
            None
        )
        .unwrap()
        .is_empty()
    );
    assert_eq!(surface.indices.len(), 6);
}

#[test]
fn inner_layers_use_only_contributing_slots_and_keep_negative_contributions() {
    let references = vec![binding([0, 6, 6], [1.0, 0.0, 0.0], Vec3::ZERO); 6];
    let mut surface = geometry();
    mask_fitted(&mut surface, &references, &[true], None).unwrap();
    assert!(
        surface.indices.is_empty(),
        "zero slots must not read an irrelevant reference"
    );
    let mut references = references;
    references[0] = binding([0, 1, 0], [1.5, -0.5, 0.0], Vec3::ZERO);
    let mut surface = geometry();
    mask_fitted(&mut surface, &references, &[true, false], None).unwrap();
    assert_eq!(
        surface.indices,
        [0, 1, 2],
        "a nonzero negative reference contributes to visibility"
    );
}

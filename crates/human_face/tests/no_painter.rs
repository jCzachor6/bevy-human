//! A build without the embedded runtime and without a painter of the host.
#![cfg(not(feature = "ips"))]

use human_core::{ErrorCode, face::FaceKind, recipe::Face};

#[test]
fn a_build_without_a_painter_reports_the_missing_feature() {
    let error = human_face::paint(FaceKind::Eyes, &Face::default()).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanUnsupportedFeature);
    assert_eq!(error.pointer, "/face/eyes");
    assert!(error.message.contains("set_painter"), "{}", error.message);
}

/// The painted skin needs a painter too: the error has the place of the skin.
#[test]
fn the_skin_without_a_painter_reports_the_missing_feature() {
    use human_core::{
        AssetId, ContentDigest, Vec2, Vec3,
        geometry::{BaseModel, Corner, Polygon},
        recipe::Skin,
        skin::{Layout, SIZE, island_boxes},
    };
    use std::collections::BTreeMap;
    // A model with one quad for each island of the skin layout.
    let mut uvs = Vec::new();
    let mut polygons = Vec::new();
    for bounds in island_boxes() {
        let first = uvs.len() as u32;
        for (x, y) in [
            (bounds[0], bounds[1]),
            (bounds[2], bounds[1]),
            (bounds[2], bounds[3]),
            (bounds[0], bounds[3]),
        ] {
            uvs.push(Vec2::new(x, y) / SIZE as f32);
        }
        polygons.push(Polygon {
            corners: (0..4)
                .map(|corner| Corner {
                    logical_vertex: 0,
                    uv: first + corner,
                })
                .collect(),
            group: "body".into(),
        });
    }
    let layout = Layout::of(&BaseModel {
        id: AssetId::new("test.core/models/boxes").unwrap(),
        digest: ContentDigest([0; 32]),
        logical_positions: vec![Vec3::ZERO],
        uvs,
        polygons,
        groups: BTreeMap::new(),
        visible_body_vertices: Vec::new(),
    })
    .unwrap();
    let error = human_face::skin::paint(&human_face::skin::SkinRequest {
        skin: &Skin::default(),
        face_seed: 0,
        age: 0.5,
        gender: 0.5,
        layout: &layout,
        eyes: None,
        fine: false,
        threads: 2,
    })
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanUnsupportedFeature);
    assert_eq!(error.pointer, "/skin");
    assert!(error.message.contains("set_painter"), "{}", error.message);
}

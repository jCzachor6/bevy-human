#![cfg(feature = "source-import")]
use human_assets::{
    PackageLimits, codec,
    data::*,
    geometry::triangulate,
    source::{obj::parse_obj, targets::parse_target},
};
use human_core::{AssetId, ContentDigest, Vec3, geometry::TargetSet};
use std::collections::BTreeMap;

const OBJ:&[u8]=b"v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nvt 0 .25\nvt 1 .25\nvt 1 1\nvt 0 1\nvt .2 .3\ng body\ns 1\nf -4/1 -3/2 -2/3\nf 1/5 3/3 4/4\n";

#[test]
fn obj_keeps_logical_ids_separate_from_uv_seams_and_converts_units_once() {
    let model = parse_obj(
        OBJ,
        AssetId::new("test.core/models/quad").unwrap(),
        0.1,
        &PackageLimits::default(),
    )
    .unwrap();
    assert_eq!(model.base.logical_positions[1], Vec3::X);
    assert_eq!(model.base.uvs[0].y, 0.75);
    let seam = &model.render.logical_to_render[0];
    assert_eq!(seam.len(), 2);
    assert_eq!(
        model.render.normals[seam[0] as usize],
        model.render.normals[seam[1] as usize]
    );
    assert_ne!(
        model.render.render_uvs[seam[0] as usize],
        model.render.render_uvs[seam[1] as usize]
    );
    let bytes = codec::model::encode_model(&model).unwrap();
    let decoded = codec::model::decode_model(&bytes, &PackageLimits::default()).unwrap();
    assert_eq!(decoded.base.logical_positions, model.base.logical_positions);
    assert_eq!(decoded.render.indices, model.render.indices);
    let mut bad = bytes.clone();
    let section_count = u32::from_le_bytes(bad[16..20].try_into().unwrap()) as usize;
    for i in 0..section_count {
        let start = 32 + i * 32;
        if &bad[start..start + 4] == b"TRIS" {
            let offset =
                u64::from_le_bytes(bad[start + 8..start + 16].try_into().unwrap()) as usize;
            bad[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            break;
        }
    }
    assert!(codec::model::decode_model(&bad, &PackageLimits::default()).is_err());
    let bad_obj = b"v 0 0 0\nvt 0 0\nf 2/1 1/1 1/1\n";
    assert!(
        parse_obj(
            bad_obj,
            AssetId::new("test.core/models/bad").unwrap(),
            0.1,
            &PackageLimits::default()
        )
        .is_err()
    );
}

#[test]
fn quad_rules_cover_convex_concave_nonplanar_and_crossed_faces() {
    assert_eq!(
        triangulate(&[Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::Y]).unwrap(),
        [[0, 1, 2], [0, 2, 3]]
    );
    let concave = [Vec3::ZERO, Vec3::X, Vec3::new(0.3, 0.3, 0.0), Vec3::Y];
    assert_eq!(triangulate(&concave).unwrap().len(), 2);
    let nonplanar = [Vec3::ZERO, Vec3::X, Vec3::new(0.3, 0.3, 1.0), Vec3::Y];
    assert_eq!(triangulate(&nonplanar).unwrap(), [[0, 1, 2], [0, 2, 3]]);
    assert!(triangulate(&[Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0), Vec3::Y, Vec3::X]).is_err());
    assert!(triangulate(&[Vec3::ZERO; 4]).is_err());
}

#[test]
fn sparse_data_and_macro_links_validate_without_a_source_runtime() {
    let limits = PackageLimits::default();
    let values = parse_target(b"1 2 0 -3\n", 4, 0.1, &limits).unwrap();
    assert_eq!(values[0].vertex, 1);
    assert_eq!(values[0].delta, Vec3::new(0.2, 0.0, -0.3));
    for bytes in [
        b"1 0 0 0\n1 1 1 1\n".as_slice(),
        b"4 1 1 1\n",
        b"1 NaN 0 0\n",
    ] {
        assert!(parse_target(bytes, 4, 0.1, &limits).is_err());
    }
    let data = ImportedTargets {
        base_digest: ContentDigest::of(b"base"),
        targets: TargetSet {
            targets: BTreeMap::from([("native/target".into(), values)]),
        },
        controls: NativeControls {
            details: BTreeMap::new(),
            components: BTreeMap::from([(
                "shape".into(),
                MacroComponent {
                    body_field: "height".into(),
                    values: vec!["short".into(), "tall".into()],
                    knots: vec![0.0, 1.0],
                },
            )]),
            groups: vec![MacroGroup {
                name: "shape".into(),
                components: vec!["shape".into()],
                entries: vec![
                    MacroEntry {
                        label: "short".into(),
                        components: vec![0],
                        target: None,
                    },
                    MacroEntry {
                        label: "tall".into(),
                        components: vec![1],
                        target: Some("native/target".into()),
                    },
                ],
                implicit_zero_combinations: 0,
            }],
        },
    };
    let bytes = codec::targets::encode_targets(&data).unwrap();
    let decoded = codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits).unwrap();
    assert!(decoded.controls.groups[0].entries[0].target.is_none());
    assert!(
        codec::targets::decode_targets(&bytes, ContentDigest::of(b"other"), 4, &limits).is_err()
    );
    assert!(codec::targets::decode_targets(&bytes, data.base_digest, 1, &limits).is_err());

    // Two targets can move the same vertex. One target can name a vertex one time only.
    let mut shared = data.clone();
    let first = shared.targets.targets["native/target"].clone();
    shared.targets.targets.insert("native/other".into(), first);
    let bytes = codec::targets::encode_targets(&shared).unwrap();
    let decoded = codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits).unwrap();
    assert_eq!(decoded.targets.targets.len(), 2);
    let mut repeated = data.clone();
    let list = repeated.targets.targets.get_mut("native/target").unwrap();
    list.push(list[0]);
    let refused = codec::targets::encode_targets(&repeated)
        .and_then(|bytes| codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits));
    assert!(refused.is_err());
}

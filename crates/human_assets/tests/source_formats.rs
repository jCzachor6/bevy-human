#![cfg(feature = "source-import")]
use human_assets::{
    PackageLimits, codec,
    data::*,
    geometry::triangulate,
    source::{
        obj::parse_obj,
        remove::{VertexMap, remove_groups},
        targets::parse_target,
    },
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
    assert_eq!(decoded.render.normals, model.render.normals);
    assert_eq!(
        decoded.render.logical_to_render,
        model.render.logical_to_render
    );
    // Format 2 leaves out the render topology. Format 1 files hold it, and it must agree.
    let tags = [
        *b"META", *b"POSI", *b"TEXC", *b"FACE", *b"CORN", *b"VIDX", *b"TRIS",
    ];
    let plain = codec::Container::decode(&bytes, &tags, &PackageLimits::default()).unwrap();
    assert!(!plain.contains(*b"TRIS"));
    let bytes = format_1_model(&bytes, &model);
    let decoded = codec::model::decode_model(&bytes, &PackageLimits::default()).unwrap();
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

/// A model file of package format 1: the format 2 sections and the render topology.
fn format_1_model(bytes: &[u8], model: &ImportedModel) -> Vec<u8> {
    use codec::*;
    let limits = PackageLimits::default();
    let tags = [*b"META", *b"POSI", *b"TEXC", *b"FACE", *b"CORN", *b"VIDX"];
    let container = Container::decode(bytes, &tags, &limits).unwrap();
    let mut sections = Vec::new();
    for (tag, format) in tags.into_iter().zip([UTF8, VEC3, VEC2, U32, U32, U32]) {
        let section = container.get(tag, format).unwrap();
        sections.push(Section {
            tag,
            format,
            count: section.count as u64,
            bytes: section.bytes.to_vec(),
            required: true,
        });
    }
    let render = &model.render;
    let mut offsets = vec![0];
    let mut adjacency = Vec::new();
    for entries in &render.logical_to_render {
        adjacency.extend(entries);
        offsets.push(adjacency.len() as u32);
    }
    sections.extend([
        u32_section(*b"RMAP", &render.render_to_logical),
        u32_section(*b"RUVS", &render.render_uvs),
        u32_section(*b"TRIS", &render.indices),
        u32_section(*b"TPOL", &render.triangle_polygons),
        u32_section(*b"ADJO", &offsets),
        u32_section(*b"ADJI", &adjacency),
        floats_section(
            *b"NORM",
            VEC3,
            render.normals.iter().flat_map(|n| n.to_array()),
        ),
    ]);
    encode(sections).unwrap()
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
        grid: None,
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

#[test]
fn grid_targets_come_back_bit_for_bit_or_stay_f32() {
    let limits = PackageLimits::default();
    let source = b"0 2 0 -3\n2 0.001 -10.67 1.5\n3 -0.004 0.333 32.767\n";
    let values = parse_target(source, 4, 0.1, &limits).unwrap();
    let grid = TargetGrid {
        divisor: 1000,
        scale: 0.1,
    };
    let mut data = ImportedTargets {
        base_digest: ContentDigest::of(b"base"),
        targets: TargetSet {
            targets: BTreeMap::from([
                ("a".into(), values.clone()),
                ("b".into(), values[1..].iter().rev().copied().collect()),
            ]),
        },
        controls: NativeControls {
            details: BTreeMap::new(),
            components: BTreeMap::new(),
            groups: Vec::new(),
        },
        grid: Some(grid),
    };
    let sections = |bytes: &[u8]| {
        let container =
            codec::Container::decode(bytes, &[*b"META", *b"DELT", *b"VSTP", *b"QDLT"], &limits)
                .unwrap();
        [*b"DELT", *b"VSTP", *b"QDLT"].map(|tag| container.contains(tag))
    };
    let same = |a: &ImportedTargets, b: &ImportedTargets| {
        assert_eq!(a.targets.targets.len(), b.targets.targets.len());
        for (id, values) in &a.targets.targets {
            let other = &b.targets.targets[id];
            assert_eq!(values.len(), other.len());
            for (x, y) in values.iter().zip(other) {
                assert_eq!(x.vertex, y.vertex);
                assert_eq!(
                    x.delta.to_array().map(f32::to_bits),
                    y.delta.to_array().map(f32::to_bits)
                );
            }
        }
    };
    let bytes = codec::targets::encode_targets(&data).unwrap();
    assert_eq!(sections(&bytes), [false, true, true]);
    let decoded = codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits).unwrap();
    assert_eq!(decoded.grid, Some(grid));
    same(&data, &decoded);

    // A value off the grid, a count out of the 16-bit range, and -0 keep the f32 records.
    for extra in ["1 0.0001 0 0\n", "1 32.768 0 0\n", "1 -0 0 0\n"] {
        let mut off = data.clone();
        off.targets.targets.insert(
            "c".into(),
            parse_target(extra.as_bytes(), 4, 0.1, &limits).unwrap(),
        );
        let bytes = codec::targets::encode_targets(&off).unwrap();
        assert_eq!(sections(&bytes), [true, false, false], "{extra}");
        let decoded = codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits).unwrap();
        assert_eq!(decoded.grid, None);
        same(&off, &decoded);
    }

    // A vertex step past the model is refused.
    data.targets.targets.get_mut("a").unwrap()[1].vertex = 4;
    let bytes = codec::targets::encode_targets(&data).unwrap();
    assert!(codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits).is_err());
}

#[test]
fn zstd_frames_hold_one_container_inside_the_file_limit() {
    let limits = PackageLimits::default();
    let model = parse_obj(
        OBJ,
        AssetId::new("test.core/models/quad").unwrap(),
        0.1,
        &limits,
    )
    .unwrap();
    let plain = codec::model::encode_model(&model).unwrap();
    let packed = codec::pack(&plain).unwrap();
    assert_eq!(packed[..4], codec::ZSTD_MAGIC);
    assert_eq!(
        codec::unpack(&packed, &limits).unwrap().as_ref(),
        plain.as_slice()
    );
    let decoded = codec::model::decode_model(&packed, &limits).unwrap();
    assert_eq!(decoded.base.logical_positions, model.base.logical_positions);

    let mut trailing = packed.clone();
    trailing.push(0);
    assert!(codec::unpack(&trailing, &limits).is_err());
    assert!(codec::unpack(&packed[..packed.len() - 1], &limits).is_err());
    let small = PackageLimits {
        file_bytes: plain.len() as u64 - 1,
        json_bytes: 1,
        ..PackageLimits::default()
    };
    assert!(codec::unpack(&packed, &small).is_err());
    let exact = PackageLimits {
        file_bytes: plain.len() as u64,
        json_bytes: 1,
        ..PackageLimits::default()
    };
    assert!(codec::unpack(&packed, &exact).is_ok());
}

#[test]
fn removed_helper_groups_take_their_polygons_uvs_and_vertices() {
    let obj = b"v 0 0 0\nv 10 0 0\nv 10 10 0\nv 50 50 50\nv 60 50 50\nv 60 60 50\nv 0 10 0\n\
vt 0 0\nvt 1 0\nvt 1 1\nvt .5 .5\nvt .9 .9\n\
g body\nf 1/1 2/2 3/3\nf 1/1 3/3 7/4\ng helper-x\nf 4/5 5/2 6/3\n";
    let limits = PackageLimits::default();
    let id = AssetId::new("test.core/models/removed").unwrap();
    let full = parse_obj(obj, id.clone(), 0.1, &limits).unwrap();
    let mut model = full.clone();
    let map = remove_groups(&mut model, &["helper-x".to_string()]).unwrap();
    assert_eq!(map.removed(), [[3, 5]]);
    assert_eq!((map.source_vertices(), map.vertices()), (7, 4));
    assert_eq!(
        model.base.logical_positions,
        [0, 1, 2, 6].map(|i| full.base.logical_positions[i])
    );
    assert_eq!(model.base.polygons.len(), 2);
    let corners: Vec<_> = model.base.polygons[1]
        .corners
        .iter()
        .map(|c| c.logical_vertex)
        .collect();
    assert_eq!(corners, [0, 2, 3]);
    // The fifth UV coordinate belonged to the removed polygon only.
    assert_eq!(model.base.uvs, full.base.uvs[..4]);
    assert_eq!(model.base.groups.keys().collect::<Vec<_>>(), ["body"]);
    assert_eq!(model.base.groups["body"], [0, 1, 2, 3]);
    assert_eq!(model.metadata.smoothing.len(), 2);
    assert_eq!(model.metadata.removed_source_vertices, [[3, 5]]);
    assert_ne!(model.base.digest, full.base.digest);
    assert_eq!(model.render.indices.len(), 6);
    assert_eq!(VertexMap::of_model(&model).unwrap(), map);
    let bytes = codec::model::encode_model(&model).unwrap();
    let decoded = codec::model::decode_model(&bytes, &limits).unwrap();
    assert_eq!(decoded.metadata.removed_source_vertices, [[3, 5]]);

    // A kept polygon must not use a removed vertex, and a removed group must exist.
    let shared = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 2 2 2\nvt 0 0\n\
g body\nf 1/1 2/1 4/1\ng helper-x\nf 2/1 3/1 4/1\n";
    let mut model = parse_obj(shared, id, 0.1, &limits).unwrap();
    assert!(remove_groups(&mut model, &["helper-x".to_string()]).is_err());
    let mut model = full.clone();
    assert!(remove_groups(&mut model, &["helper-y".to_string()]).is_err());
    // Without a group to remove, the map keeps every vertex and the model stays.
    let mut model = full.clone();
    let map = remove_groups(&mut model, &[]).unwrap();
    assert_eq!(map.vertices(), 7);
    assert_eq!(model.base.digest, full.base.digest);
}

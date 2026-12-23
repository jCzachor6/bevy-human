//! Codec rules of package format 2 with small models and targets made in code.
use human_assets::{PackageLimits, codec, data::*, geometry::triangulate};
use human_core::{
    AssetId, ContentDigest, Vec2, Vec3,
    attachment::{Cloth, Fabric},
    geometry::{BaseModel, Corner, Polygon, SparseDelta, TargetSet},
};
use std::collections::BTreeMap;

/// Two triangles of a square. Logical vertex 0 has a UV seam: the faces give it two UVs.
fn quad() -> ImportedModel {
    let face = |corners: [(u32, u32); 3]| Polygon {
        corners: corners
            .into_iter()
            .map(|(logical_vertex, uv)| Corner { logical_vertex, uv })
            .collect(),
        group: "body".into(),
    };
    let mut model = ImportedModel {
        base: BaseModel {
            id: AssetId::new("test.core/models/quad").unwrap(),
            digest: ContentDigest::of(b"quad"),
            logical_positions: vec![Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::Y],
            uvs: vec![
                Vec2::new(0.0, 0.75),
                Vec2::new(1.0, 0.75),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 0.0),
                Vec2::new(0.2, 0.7),
            ],
            polygons: vec![
                face([(0, 0), (1, 1), (2, 2)]),
                face([(0, 4), (2, 2), (3, 3)]),
            ],
            groups: BTreeMap::from([("body".into(), vec![0, 1, 2, 3])]),
            visible_body_vertices: vec![0, 1, 2, 3],
        },
        metadata: GeometryMetadata {
            normal_policy: NormalPolicy::SmoothLogical,
            source_units_to_meters: 0.1,
            uv_v_flipped: true,
            visible_groups: vec!["body".into()],
            geometry_ranges: BTreeMap::new(),
            joint_ranges: BTreeMap::new(),
            smoothing: vec!["1".into(); 2],
            materials: vec!["default".into(); 2],
            removed_source_vertices: Vec::new(),
        },
        render: RenderTopology::default(),
    };
    model.render = human_assets::geometry::build_topology(&model).unwrap();
    model
}

/// A garment with the vertices of the square, each on one vertex of a body with four.
fn garment(cloth: Option<Cloth>) -> ImportedAttachment {
    ImportedAttachment {
        id: AssetId::new("test.core/clothes/cape").unwrap(),
        source_uuid: "cape".into(),
        base_digest: ContentDigest::of(b"body"),
        mesh: quad(),
        references: (0..4)
            .map(|i| FitReference {
                vertices: [i; 3],
                weights: [1.0, 0.0, 0.0],
                offset: Vec3::Z,
            })
            .collect(),
        scale: [None, None, None],
        delete_vertices: Vec::new(),
        z_depth: 90,
        material: AssetId::new("test.core/materials/cape").unwrap(),
        affine_sum_tolerance: 2e-5,
        cloth,
        subdivision: 0,
    }
}

#[test]
fn a_garment_file_holds_how_it_moves_and_a_garment_without_that_is_unchanged() {
    let limits = PackageLimits::default();
    let decode = |bytes: &[u8]| {
        codec::attachment::decode_attachment(bytes, ContentDigest::of(b"body"), 4, &limits)
    };
    let cloth = Cloth {
        free: vec![0.0, 0.0, 0.25, 1.0],
        fabric: Fabric::WOOL,
    };
    let bytes = codec::attachment::encode_attachment(&garment(Some(cloth.clone()))).unwrap();
    assert_eq!(decode(&bytes).unwrap().cloth, Some(cloth.clone()));
    let plain = codec::attachment::encode_attachment(&garment(None)).unwrap();
    assert_eq!(decode(&plain).unwrap().cloth, None);
    let text = String::from_utf8_lossy(&plain);
    assert!(!text.contains("fabric") && !text.contains("FREE"));
    // A garment that its program wants refined says so; the others say nothing.
    let mut smooth = garment(None);
    smooth.subdivision = 1;
    let bytes = codec::attachment::encode_attachment(&smooth).unwrap();
    assert_eq!(decode(&bytes).unwrap().subdivision, 1);
    assert!(!text.contains("subdivision") && decode(&plain).unwrap().subdivision == 0);
    smooth.subdivision = 3;
    let bytes = codec::attachment::encode_attachment(&smooth).unwrap();
    assert!(decode(&bytes).is_err());
    // A weight for a vertex is missing.
    let mut short = cloth;
    short.free.pop();
    let bytes = codec::attachment::encode_attachment(&garment(Some(short))).unwrap();
    assert!(decode(&bytes).is_err());
}

/// A delta component as an import of a decimal source value in decimetres made it.
fn source(text: &str) -> f32 {
    text.parse::<f32>().unwrap() * 0.1
}

fn delta(vertex: u32, values: [&str; 3]) -> SparseDelta {
    SparseDelta {
        vertex,
        delta: Vec3::from_array(values.map(source)),
    }
}

#[test]
fn a_model_file_holds_no_render_topology_and_a_format_1_file_must_agree_with_it() {
    let model = quad();
    let seam = &model.render.logical_to_render[0];
    assert_eq!(seam.len(), 2);
    assert_eq!(
        model.render.normals[seam[0] as usize],
        model.render.normals[seam[1] as usize]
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
    // The removed source ranges of a base stay in its metadata.
    let mut removed = quad();
    removed.metadata.removed_source_vertices = vec![[4, 7]];
    let bytes = codec::model::encode_model(&removed).unwrap();
    let decoded = codec::model::decode_model(&bytes, &PackageLimits::default()).unwrap();
    assert_eq!(decoded.metadata.removed_source_vertices, [[4, 7]]);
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

fn controls() -> NativeControls {
    NativeControls {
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
    }
}

#[test]
fn sparse_data_and_macro_links_validate_without_a_source_runtime() {
    let limits = PackageLimits::default();
    let data = ImportedTargets {
        base_digest: ContentDigest::of(b"base"),
        targets: TargetSet {
            targets: BTreeMap::from([("native/target".into(), vec![delta(1, ["2", "0", "-3"])])]),
        },
        controls: controls(),
        grid: None,
    };
    let bytes = codec::targets::encode_targets(&data).unwrap();
    let decoded = codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits).unwrap();
    assert!(decoded.controls.groups[0].entries[0].target.is_none());
    assert_eq!(
        decoded.targets.targets["native/target"][0].delta,
        Vec3::new(0.2, 0.0, -0.3)
    );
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
    // A target that names an unknown target is refused.
    let mut unresolved = data.clone();
    unresolved.targets.targets.clear();
    assert!(
        codec::targets::encode_targets(&unresolved)
            .and_then(|bytes| codec::targets::decode_targets(&bytes, data.base_digest, 4, &limits))
            .is_err()
    );
}

#[test]
fn grid_targets_come_back_bit_for_bit_or_stay_f32() {
    let limits = PackageLimits::default();
    let values = vec![
        delta(0, ["2", "0", "-3"]),
        delta(2, ["0.001", "-10.67", "1.5"]),
        delta(3, ["-0.004", "0.333", "32.767"]),
    ];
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
    for extra in ["0.0001", "32.768", "-0"] {
        let mut off = data.clone();
        off.targets
            .targets
            .insert("c".into(), vec![delta(1, [extra, "0", "0"])]);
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
#[cfg(feature = "source-import")]
fn zstd_frames_hold_one_container_inside_the_file_limit() {
    let limits = PackageLimits::default();
    let model = quad();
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

//! The committed wardrobe of sewn garments, and its two outfits.
use human_assets::{
    PackageLimits, ValidatedPackage,
    package::merge_catalogs,
    source::{Sewing, clothing::build_wardrobe},
};
use human_core::{AssetId, Vec3, garment::Tile};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

const REVISION: &str = "sewn-hm08-v4";

fn root() -> PathBuf {
    PathBuf::from(std::env::var_os("HUMAN_TEST_PACKAGE_ROOT").expect("set HUMAN_TEST_PACKAGE_ROOT"))
}

fn open(path: &str) -> ValidatedPackage {
    ValidatedPackage::open(
        &root().join(path).join("manifest.human.pack.json"),
        &PackageLimits::default(),
    )
    .unwrap()
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and human.wardrobe/sewn-hm08-v4"]
fn each_sewn_garment_is_complete_and_follows_the_body() {
    let core = open("human.core/hm08-v1");
    let wardrobe = open(&format!("human.wardrobe/{REVISION}"));
    let model_id: AssetId = "human.core/models/hm08".parse().unwrap();
    let model = core.load_model(&model_id).unwrap();
    merge_catalogs(&[core, wardrobe.clone()]).unwrap();
    for garment in human_clothes::wardrobe::GARMENTS {
        let id: AssetId = format!("human.wardrobe/clothes/{}", garment.name)
            .parse()
            .unwrap();
        let entry = &wardrobe.catalog.attachments[&id];
        assert_eq!(entry.z_depth, garment.z_depth, "{id}");
        let material = wardrobe.load_material(&entry.default_material).unwrap();
        let sewn = material.garment.expect(garment.name);
        assert!(sewn.is_valid(), "{id}");
        let data = wardrobe
            .load_attachment(&id, model.base.digest, model.base.logical_positions.len())
            .unwrap();
        // Each corner of a triangle takes its image from the same tile.
        for polygon in &data.mesh.base.polygons {
            let tile = |k: usize| {
                let uv = data.mesh.base.uvs[polygon.corners[k].uv as usize];
                Tile::of(uv)
            };
            assert!(tile(0) == tile(1) && tile(1) == tile(2), "{id}");
        }
        if let Some(cloth) = &data.cloth {
            assert!(cloth.free.iter().all(|w| (0.0..=1.0).contains(w)), "{id}");
        }
    }
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and human.wardrobe/sewn-hm08-v4"]
fn no_garment_makes_a_hole_in_the_skin() {
    let core = open("human.core/hm08-v1");
    let wardrobe = open(&format!("human.wardrobe/{REVISION}"));
    let model = core
        .load_model(&"human.core/models/hm08".parse().unwrap())
        .unwrap()
        .base;
    let joint = |name: &str| {
        let ids = &model.groups[&format!("joint-{name}")];
        let sum: Vec3 = ids
            .iter()
            .map(|id| model.logical_positions[*id as usize])
            .sum();
        sum / ids.len() as f32
    };
    // The head is above the plane from the point of the chin to the middle of the neck.
    let chin = joint("jaw");
    let neck = (joint("head") + joint("neck")) * 0.5;
    let slope = (neck.y - chin.y) / (neck.z - chin.z);
    let on_head = |id: &u32| {
        let p = model.logical_positions[*id as usize];
        p.y > chin.y + slope * (p.z - chin.z)
    };
    let skin: Vec<Vec<u32>> = model
        .polygons
        .iter()
        .filter(|polygon| polygon.group == "body")
        .map(|polygon| polygon.corners.iter().map(|c| c.logical_vertex).collect())
        .collect();
    let mut holes = Vec::new();
    for id in wardrobe.catalog.attachments.keys() {
        let garment = wardrobe
            .load_attachment(id, model.digest, model.logical_positions.len())
            .unwrap();
        let hidden: BTreeSet<u32> = garment.delete_vertices.into_iter().collect();
        let covered = || {
            skin.iter()
                .filter(|p| p.iter().all(|id| hidden.contains(id)))
        };
        let sides = |p: &Vec<u32>| {
            let n = p.len();
            let side = |k: usize| (p[k].min(p[(k + 1) % n]), p[k].max(p[(k + 1) % n]));
            (0..n).map(side).collect::<Vec<_>>()
        };
        let mut shared: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for side in covered().flat_map(sides) {
            *shared.entry(side).or_default() += 1;
        }
        let head = covered().filter(|p| p.iter().any(on_head)).count();
        let lone = covered()
            .filter(|p| sides(p).iter().all(|side| shared[side] == 1))
            .count();
        if head + lone > 0 {
            holes.push(format!("{id}: {head} on the head, {lone} alone"));
        }
    }
    assert!(holes.is_empty(), "hidden polygons: {holes:#?}");
}

#[test]
#[ignore = "requires HUMAN_TEST_PACKAGE_ROOT with human.core and human.wardrobe/sewn-hm08-v4"]
fn a_garment_that_is_sewn_again_has_the_same_bytes() {
    let core = open("human.core/hm08-v1");
    let wardrobe = open(&format!("human.wardrobe/{REVISION}"));
    let output = std::env::temp_dir().join(format!("human-wardrobe-{}", std::process::id()));
    let only = ["leather-bracers".to_string(), "silver-necklace".to_string()];
    let again = build_wardrobe(
        &core,
        Some(&wardrobe),
        &Sewing {
            only: &only,
            programs: None,
        },
        &output,
        "sewn-again",
        &PackageLimits::default(),
    );
    let same = again.map(|again| {
        only.iter().all(|name| {
            let path = format!("attachments/{name}.hbin");
            again.read_payload(&path).unwrap() == wardrobe.read_payload(&path).unwrap()
        })
    });
    std::fs::remove_dir_all(&output).unwrap();
    assert!(
        same.unwrap(),
        "run build-wardrobe after a change of a program or the tailor"
    );
}

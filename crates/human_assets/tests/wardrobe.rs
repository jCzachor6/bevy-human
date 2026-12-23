//! The committed wardrobe of sewn garments, and its two outfits.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    package::merge_catalogs,
    source::{Sewing, clothing::build_generated_wardrobe},
};
use human_core::{AssetId, garment::Tile};
use std::path::PathBuf;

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
    assert!(
        !body_assets(&model, &core.load_targets(&model_id).unwrap())
            .unwrap()
            .is_empty()
    );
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
fn a_garment_that_is_sewn_again_has_the_same_bytes() {
    let core = open("human.core/hm08-v1");
    let wardrobe = open(&format!("human.wardrobe/{REVISION}"));
    let output = std::env::temp_dir().join(format!("human-wardrobe-{}", std::process::id()));
    let only = ["leather-bracers".to_string(), "silver-necklace".to_string()];
    let again = build_generated_wardrobe(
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

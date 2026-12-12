use human_core::ContentDigest;

pub(super) fn model(half: bool) -> Result<&'static [u8], String> {
    let (bytes, hash): (&[u8], &str) = if half {
        (
            include_bytes!("upstream/tiny_nedo_v3_w32.f16.bin"),
            "d700d18e84e3bcfa5d6d875dee2042414ba02f8734d7bcb8e3e0b428b81731a6",
        )
    } else {
        (
            include_bytes!("upstream/tiny_nedo_v3_w32.f32.bin"),
            "72b518e2f42c788a4bb2090f354611052b607dc972e4bbea0f942b801737a9b1",
        )
    };
    if ContentDigest::of(bytes).to_string() != hash {
        return Err("tinyNeDO v3 checkpoint checksum mismatch".into());
    }
    Ok(bytes)
}

#[test]
fn both_checkpoints_match_the_shipped_v3_manifest() {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("upstream/tiny_nedo_v3_w32.manifest.json")).unwrap();
    assert_eq!(manifest["width"], 32);
    assert_eq!(manifest["total_elements"], 13_384);
    for (half, key, width) in [(true, "f16_bytes", 2), (false, "f32_bytes", 4)] {
        let bytes = model(half).unwrap();
        assert_eq!(manifest[key], bytes.len());
        assert_eq!(bytes.len(), width * 13_384);
    }
}

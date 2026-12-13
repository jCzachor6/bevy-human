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

/// SHA-256 of the compact FP32 pack of the generated modules (wave 8 A22 `weights_packed.f32.bin`).
pub(super) const COMPACT_SHA256: &str =
    "a6e19e76df923ecf85c7bc4cf086e8e48dfea6a0382144aae58a040d4f5d4eec";

/// The 13,222 FP32 values of the generated modules: the v3 tensors in checkpoint order without the
/// padding rows and columns of `w1`, `d2` and `s2`. The checkpoint stores `w1` as [12, 32] with nine
/// live rows and the two three-channel heads as [32, 4] plus four biases.
pub(super) fn compact() -> Result<Vec<u8>, String> {
    let padded = model(false)?;
    let mut out = Vec::with_capacity(13_222 * 4);
    let mut copy = |start: usize, end: usize| out.extend_from_slice(&padded[4 * start..4 * end]);
    copy(0, 288); // w1, rows 0..9
    copy(384, 7840); // b1 .. d1_b
    for row in 0..32 {
        copy(7840 + 4 * row, 7840 + 4 * row + 3); // d2_w, columns 0..3
    }
    copy(7968, 7971); // d2_b
    copy(7972, 9028); // s1_w, s1_b
    for row in 0..32 {
        copy(9028 + 4 * row, 9028 + 4 * row + 3); // s2_w, columns 0..3
    }
    copy(9156, 9159); // s2_b
    copy(9160, 13_384); // wc1 .. ws2_b
    if ContentDigest::of(&out).to_string() != COMPACT_SHA256 {
        return Err("compact tinyNeDO v3 pack checksum mismatch".into());
    }
    Ok(out)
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

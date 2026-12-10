use human_assets::{
    PackageLimits,
    codec::*,
    path::{inside, relative_path},
};

#[test]
fn wire_directory_checks_lengths_overlaps_and_required_tags() {
    let limits = PackageLimits::default();
    let bytes = encode(vec![
        u32_section(*b"DATA", &[0x1234_5678, 9]),
        Section {
            tag: *b"FUTR",
            format: BYTES,
            count: 3,
            bytes: vec![1, 2, 3],
            required: false,
        },
    ])
    .unwrap();
    assert_eq!(&bytes[..8], b"HUMANPK\0");
    let decoded = Container::decode(&bytes, &[*b"DATA"], &limits).unwrap();
    assert_eq!(
        read_u32(decoded.get(*b"DATA", U32).unwrap(), 2).unwrap(),
        [0x1234_5678, 9]
    );
    for (offset, replacement) in [
        (24, 0u64.to_le_bytes().to_vec()),
        (40, u64::MAX.to_le_bytes().to_vec()),
        (48, u64::MAX.to_le_bytes().to_vec()),
        (56, u64::MAX.to_le_bytes().to_vec()),
        (70, 1u16.to_le_bytes().to_vec()),
        (72, 96u64.to_le_bytes().to_vec()),
    ] {
        let mut bad = bytes.clone();
        bad[offset..offset + replacement.len()].copy_from_slice(&replacement);
        assert!(
            Container::decode(&bad, &[*b"DATA"], &limits).is_err(),
            "offset {offset}"
        );
    }
    for length in [0, 7, 31, 40, 95] {
        assert!(Container::decode(&bytes[..length], &[*b"DATA"], &limits).is_err());
    }
    let small = PackageLimits {
        sections: 1,
        ..limits
    };
    assert!(Container::decode(&bytes, &[*b"DATA"], &small).is_err());
}

#[test]
fn package_paths_reject_traversal_and_symlink_escape() {
    for path in [
        "../outside",
        "a/../../b",
        "/etc/passwd",
        "a\\b",
        "https://host/file",
        "a//b",
        "a/./b",
    ] {
        assert!(relative_path(path).is_err(), "{path}");
    }
    let root = std::env::temp_dir().join(format!(
        "human-path-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("package")).unwrap();
    std::fs::write(root.join("outside"), b"x").unwrap();
    std::fs::write(root.join("package/file"), b"y").unwrap();
    assert!(inside(&root.join("package"), "file").is_ok());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("outside"), root.join("package/escape")).unwrap();
        assert!(inside(&root.join("package"), "escape").is_err());
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn manifest_checksums_and_paths_fail_before_payload_use() {
    use human_assets::{
        ValidatedPackage,
        package::{PackageManifest, PayloadEntry, PayloadKind},
    };
    use human_core::{ContentDigest, PackageId};
    use std::collections::BTreeMap;
    let root = std::env::temp_dir().join(format!(
        "human-manifest-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let mut manifest = PackageManifest {
        id: PackageId::new("test.core").unwrap(),
        revision: "test-v1".into(),
        format_major: 1,
        generation_profile: "human-default".into(),
        content_digest: ContentDigest([0; 32]),
        dependencies: BTreeMap::new(),
        model_digests: BTreeMap::new(),
        assets: BTreeMap::new(),
        payloads: vec![PayloadEntry {
            path: "catalog.json".into(),
            bytes: 2,
            digest: ContentDigest::of(b"[]"),
            required: true,
            kind: PayloadKind::Catalog,
        }],
    };
    manifest.content_digest = manifest.calculate_digest().unwrap();
    let path = root.join("manifest.human.pack.json");
    std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    std::fs::write(root.join("catalog.json"), b"{}").unwrap();
    assert_eq!(
        ValidatedPackage::open(&path, &PackageLimits::default())
            .unwrap_err()
            .code,
        "HUMAN_PACKAGE_CHECKSUM"
    );
    // A catalog that this release cannot read, such as the catalog of a package made by
    // an earlier release, gives an error that names the file.
    let old = br#"{"attachments":{"test.core/teeth/base":{"slots":["teeth"]}}}"#;
    manifest.payloads[0].bytes = old.len() as u64;
    manifest.payloads[0].digest = ContentDigest::of(old);
    manifest.content_digest = manifest.calculate_digest().unwrap();
    std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    std::fs::write(root.join("catalog.json"), old).unwrap();
    let error = ValidatedPackage::open(&path, &PackageLimits::default()).unwrap_err();
    assert_eq!(error.code, "HUMAN_ASSET_DATA");
    assert_eq!(
        error.context,
        std::fs::canonicalize(&root)
            .unwrap()
            .join("catalog.json")
            .display()
            .to_string()
    );
    assert!(
        error
            .message
            .starts_with("the catalog is not of this release of the tools: "),
        "{}",
        error.message
    );
    manifest.payloads[0].path = "../outside".into();
    manifest.content_digest = manifest.calculate_digest().unwrap();
    std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert_eq!(
        ValidatedPackage::open(&path, &PackageLimits::default())
            .unwrap_err()
            .code,
        "HUMAN_ASSET_PATH"
    );
    std::fs::remove_dir_all(root).unwrap();
}

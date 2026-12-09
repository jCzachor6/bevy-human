//! The compiled face programs of this crate against their sources.
use human_core::{
    ContentDigest,
    face::{FaceKind, program, program_digest},
};
use std::path::Path;

/// A program that is older than its source fails here: run `scripts/build-ips.sh`.
#[test]
fn compiled_programs_match_their_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sources = root.join("../../assets/ips");
    // The sources are not in the published crate.
    if !sources.is_dir() {
        return;
    }
    for name in ["pupil", "lashes", "eyebrows"] {
        let source = std::fs::read(sources.join(format!("{name}.ips"))).expect("source");
        let recorded =
            std::fs::read_to_string(root.join(format!("programs/{name}.sha256"))).expect("hash");
        assert_eq!(
            ContentDigest::of(&source).to_string(),
            recorded.trim(),
            "{name}.iprop is older than {name}.ips"
        );
    }
}

#[test]
fn each_part_has_its_own_program_and_digest() {
    let digests = FaceKind::ALL.map(program_digest);
    for (kind, digest) in FaceKind::ALL.into_iter().zip(digests) {
        assert!(!program(kind).is_empty());
        assert_eq!(digest, ContentDigest::of(program(kind)));
    }
    assert!(digests[0] != digests[1] && digests[1] != digests[2] && digests[0] != digests[2]);
}

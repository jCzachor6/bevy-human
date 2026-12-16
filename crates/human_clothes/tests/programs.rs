//! The compiled clothing programs must come from the repository sources.
//! Run `scripts/build-ips.sh` after changing a source in `assets/ips/clothes`.

use human_core::ContentDigest;
use std::{fs, path::Path};

#[test]
fn compiled_programs_match_their_sources() {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ips/clothes");
    if !sources.exists() {
        // Published-crate runs carry no source assets; there is nothing to check.
        return;
    }
    for program in human_clothes::programs::ALL {
        let source = fs::read(sources.join(format!("{}.ips", program.name))).expect("read source");
        let hash = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("programs/{}.sha256", program.name)),
        )
        .expect("read hash");
        assert_eq!(
            hash.trim(),
            ContentDigest::of(&source).to_string(),
            "program {} is stale; run scripts/build-ips.sh",
            program.name
        );
        assert_eq!(program.digest(), ContentDigest::of(program.bytes));
    }
}

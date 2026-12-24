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

#[test]
fn compiled_wardrobe_programs_match_their_sources() {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ips/clothes");
    if !sources.exists() {
        return;
    }
    // One hash of all sources, in the order of their folders and names.
    let mut all = Vec::new();
    for folder in ["fabrics", "trims", "patterns"] {
        let mut files: Vec<_> = fs::read_dir(sources.join(folder))
            .expect("read a folder of sources")
            .map(|entry| entry.expect("read an entry").path())
            .filter(|path| path.extension().is_some_and(|e| e == "ips"))
            .collect();
        files.sort();
        for file in files {
            all.extend(fs::read(file).expect("read a source"));
        }
    }
    let hash = Path::new(env!("CARGO_MANIFEST_DIR")).join("programs/sources.sha256");
    assert_eq!(
        fs::read_to_string(hash).expect("read the hash").trim(),
        ContentDigest::of(&all).to_string(),
        "a program of the wardrobe is stale; run scripts/build-ips.sh"
    );
}

#[test]
fn a_garment_lies_over_garments_with_a_smaller_depth() {
    use human_clothes::wardrobe::GARMENTS;
    for (i, garment) in GARMENTS.iter().enumerate() {
        human_clothes::dimension_scales(garment.dimension).expect(garment.name);
        for name in garment.over {
            let under = GARMENTS[..i]
                .iter()
                .find(|other| other.name == *name)
                .unwrap_or_else(|| panic!("{} comes before {name}", garment.name));
            assert!(under.z_depth < garment.z_depth, "{} {name}", garment.name);
            assert_eq!(under.form, garment.form, "{} {name}", garment.name);
        }
        let same = |other: &human_clothes::wardrobe::Garment| other.name == garment.name;
        assert!(!GARMENTS[..i].iter().any(same), "{}", garment.name);
    }
}

#[cfg(feature = "ips")]
#[test]
fn each_garment_program_writes_a_valid_pattern() {
    use human_clothes::{
        tailor::{Pattern, images, program},
        wardrobe::{FABRICS, GARMENTS},
    };
    for garment in GARMENTS {
        let generated = program::run(garment.program, garment.inputs).expect(garment.name);
        let lists = program::lists(&generated).expect(garment.name);
        let pattern =
            Pattern::from_lists(&lists).unwrap_or_else(|error| panic!("{}: {error}", garment.name));
        assert!(
            pattern
                .dyes
                .iter()
                .all(|(_, fabric)| *fabric < FABRICS.len()),
            "{} names a fabric that does not exist",
            garment.name
        );
        images::sheet(&generated).expect(garment.name);
    }
}

#[test]
fn garments_are_sewn_on_adults() {
    const { assert!(human_clothes::wardrobe::FormKind::AGE >= 0.5) }
}

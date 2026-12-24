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
    for name in ["pupil", "lashes", "eyebrows", "teeth", "tongue"] {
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

/// The programs of a folder share source files, so one hash covers all their sources and the
/// `shared` files of other folders. Programs that are older than a source fail here: run
/// `scripts/build-ips.sh`.
fn compiled_folder_matches_its_sources(folder: &str, shared: &[&str]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sources = root.join("../../assets/ips").join(folder);
    // The sources are not in the published crate.
    if !sources.is_dir() {
        return;
    }
    let mut files: Vec<_> = std::fs::read_dir(&sources)
        .expect("folder")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "ips"))
        .collect();
    // The script reads the files in the order of their names as bytes.
    files.sort();
    let mut all = Vec::new();
    for file in files
        .iter()
        .cloned()
        .chain(shared.iter().map(|name| sources.join(name)))
    {
        all.extend(std::fs::read(file).expect("source"));
    }
    let programs = root.join("programs").join(folder);
    let recorded = std::fs::read_to_string(programs.join("sources.sha256")).expect("hash");
    assert_eq!(
        ContentDigest::of(&all).to_string(),
        recorded.trim(),
        "the programs in {folder} are older than their sources"
    );
    // Each source with an asset has a compiled program, and no other program is there.
    let compiled = |name: &str| programs.join(format!("{name}.iprop")).is_file();
    let mut assets = 0;
    for file in &files {
        let text = std::fs::read_to_string(file).expect("source");
        let name = file.file_stem().expect("name").to_str().expect("name");
        let asset = text.lines().any(|line| line.starts_with("asset "));
        assert_eq!(compiled(name), asset, "{name}");
        assets += usize::from(asset);
    }
    let found = std::fs::read_dir(&programs)
        .expect("folder")
        .filter(|entry| {
            entry
                .as_ref()
                .expect("entry")
                .path()
                .extension()
                .is_some_and(|extension| extension == "iprop")
        })
        .count();
    assert_eq!(found, assets);
}

#[test]
fn compiled_skin_programs_match_their_sources() {
    // The scalp and the shaved beard share their outlines with the hair programs.
    compiled_folder_matches_its_sources("skin", &["../hair/layout.ips", "../hair/face.ips"]);
}

#[test]
fn compiled_makeup_programs_match_their_sources() {
    // The makeup shares the tones of the skin.
    compiled_folder_matches_its_sources("makeup", &["../skin/skin.ips"]);
}

/// Each part of the makeup is one program. Around the eyes it runs on the islands of the lids and
/// on the head, for the colours and for the maps.
#[test]
fn the_makeup_table_is_consistent() {
    use human_core::{
        makeup,
        skin::{self, Paints, Region},
    };
    let skin = skin::LAYERS.len();
    let after: Vec<_> = skin::layers().skip(skin).map(|layer| layer.name).collect();
    let own: Vec<_> = makeup::LAYERS.iter().map(|layer| layer.name).collect();
    assert_eq!(after, own, "the makeup lies over the skin");
    let mut names = std::collections::BTreeSet::new();
    let mut digests = std::collections::BTreeSet::new();
    for layer in makeup::LAYERS {
        let part = layer.name.strip_prefix("makeup/").expect("a part");
        assert_eq!(makeup::layer(part).name, layer.name);
        assert!(makeup::covers(layer) && !makeup::covers(&skin::LAYERS[0]));
        // Nobody wears makeup without asking for it, and no skin layer has its name.
        assert!(!layer.paints(None) && skin::layer(layer.name).is_none());
        let own: std::collections::BTreeSet<_> = layer
            .programs
            .iter()
            .map(|program| ContentDigest::of(program.bytes))
            .collect();
        assert_eq!(own.len(), 1, "{part}");
        assert!(digests.insert(own), "{part}");
        assert!(layer.programs.iter().all(|p| names.insert(p.name)));
        if makeup::around_eyes(layer) {
            let runs: Vec<_> = layer
                .programs
                .iter()
                .map(|p| (p.region, p.paints))
                .collect();
            for region in [Region::Lids, Region::Head] {
                for paints in [Paints::Color, Paints::Maps] {
                    assert!(
                        runs.contains(&(region, paints)),
                        "{part} {region:?} {paints:?}"
                    );
                }
            }
        }
    }
}

/// The table of the skin layers: the base paints the colours and the maps of each region, the
/// bands of a region follow each other, and each program has its own name and bytes.
#[test]
fn the_skin_table_is_consistent() {
    use human_core::skin::{BAND_OVERLAP, LAYERS, Paints, Region, TONE, programs_digest};
    assert!(!TONE.is_empty());
    let base = &LAYERS[0];
    assert_eq!(base.name, "base");
    assert!(!base.each_side);
    let mut names = std::collections::BTreeSet::new();
    let mut digests = std::collections::BTreeSet::from([ContentDigest::of(TONE)]);
    for (index, layer) in LAYERS.iter().enumerate() {
        assert!(LAYERS[..index].iter().all(|other| other.name != layer.name));
        assert!(!layer.programs.is_empty(), "{}", layer.name);
        // One program can paint both, or a region has one for its colours and one for its maps.
        for (region, kind) in Region::ALL
            .into_iter()
            .flat_map(|r| [(r, Paints::Color), (r, Paints::Maps)])
        {
            let bands: Vec<_> = layer
                .programs
                .iter()
                .filter(|program| program.region == region)
                .filter(|program| program.paints == kind || program.paints == Paints::All)
                .collect();
            let Some(first) = bands.first() else {
                assert_ne!(index, 0, "the base does not paint {region:?}: {kind:?}");
                continue;
            };
            assert_eq!(first.top, 0, "{}", first.name);
            for pair in bands.windows(2) {
                assert!(pair[1].top > pair[0].top + BAND_OVERLAP, "{}", pair[1].name);
                assert!(
                    pair[1].top + BAND_OVERLAP < region.size().1,
                    "{}",
                    pair[1].name
                );
            }
        }
        for program in layer.programs {
            assert!(names.insert(program.name), "{}", program.name);
            assert!(
                digests.insert(ContentDigest::of(program.bytes)),
                "{}",
                program.name
            );
        }
    }
    assert_eq!(programs_digest(), programs_digest());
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

//! The painted images of the compiled programs, and the recipe inputs.
#![cfg(feature = "ips")]

use human_core::{
    ContentDigest, ErrorCode,
    face::{FaceKind, eyebrows::ATLAS, program},
    recipe::{Face, FaceInput},
};

#[test]
fn each_part_paints_the_same_image_for_the_same_seed() {
    let mut face = Face {
        seed: 7,
        ..Face::default()
    };
    for (kind, size) in [
        (FaceKind::Eyes, (256, 256)),
        (FaceKind::Lashes, (256, 128)),
        (FaceKind::Eyebrows, ATLAS),
        (FaceKind::Teeth, (256, 128)),
        (FaceKind::Tongue, (128, 256)),
    ] {
        let first = human_face::paint(kind, &face).expect("image");
        assert_eq!((first.width, first.height), size);
        assert_eq!(first.rgba.len(), (size.0 * size.1 * 4) as usize);
        assert_eq!(first, human_face::paint(kind, &face).expect("image"));
        assert!(first.png().expect("png").starts_with(b"\x89PNG"));
    }
    // Another seed gives another brow; a part seed overrides the face seed.
    let brow = human_face::paint(FaceKind::Eyebrows, &face).expect("image");
    face.eyebrows.seed = Some(8);
    assert_ne!(
        brow,
        human_face::paint(FaceKind::Eyebrows, &face).expect("image")
    );
}

#[test]
fn inputs_change_the_image_and_a_wrong_input_is_an_error() {
    let mut face = Face::default();
    face.eyes
        .inputs
        .insert("iris".into(), FaceInput::Color("#2f6fd0".into()));
    let blue = human_face::paint(FaceKind::Eyes, &face).expect("image");
    // The iris ring is blue: more blue than red at 20 pixels from the centre.
    let pixel = ((128 * 256 + 148) * 4) as usize;
    assert!(blue.rgba[pixel + 2] > blue.rgba[pixel]);
    // The image is opaque, and its centre is the dark pupil.
    let (pixels, rest) = blue.rgba.as_chunks::<4>();
    assert!(rest.is_empty() && pixels.iter().all(|pixel| pixel[3] == 255));
    let centre = ((128 * 256 + 128) * 4) as usize;
    assert!(
        blue.rgba[centre..centre + 3]
            .iter()
            .all(|value| *value < 40)
    );

    // The painter refuses what the recipe validator refuses.
    face.eyes
        .inputs
        .insert("colour".into(), FaceInput::Number(1.0));
    let error = human_face::paint(FaceKind::Eyes, &face).expect_err("unknown input");
    assert_eq!(error.code, ErrorCode::HumanUnknownControl);
    assert_eq!(error.pointer, "/face/eyes/inputs/colour");
    for wrong in [
        FaceInput::Number(3.0),
        FaceInput::Color("blue".into()),
        FaceInput::Color("#2f6fd0ff".into()),
    ] {
        face.eyes.inputs.clear();
        face.eyes.inputs.insert("iris".into(), wrong);
        let error = human_face::paint(FaceKind::Eyes, &face).expect_err("wrong value");
        assert_eq!(error.code, ErrorCode::HumanRange);
        assert_eq!(error.pointer, "/face/eyes/inputs/iris");
    }
    face.eyes.inputs.clear();
    face.eyes
        .inputs
        .insert("pupil".into(), FaceInput::Color("#000000".into()));
    let error = human_face::paint(FaceKind::Eyes, &face).expect_err("wrong kind");
    assert_eq!(error.code, ErrorCode::HumanRange);
}

/// Each number input paints at both ends of its range, alone and together, for
/// several seeds. The two ends give different images.
#[test]
fn each_part_paints_over_the_full_range_of_its_inputs() {
    use human_core::face::InputKind;
    for kind in FaceKind::ALL {
        let numbers: Vec<(&str, f64, f64)> = kind
            .inputs()
            .iter()
            .filter_map(|(name, input)| match input {
                InputKind::Number { min, max } => Some((*name, *min, *max)),
                InputKind::Color => None,
            })
            .collect();
        let with = |seed: u32, values: &[(&str, f64)]| {
            let mut face = Face {
                seed,
                ..Face::default()
            };
            let part = match kind {
                FaceKind::Eyes => &mut face.eyes,
                FaceKind::Lashes => &mut face.lashes,
                FaceKind::Eyebrows => &mut face.eyebrows,
                FaceKind::Teeth => &mut face.teeth,
                FaceKind::Tongue => &mut face.tongue,
            };
            for (name, value) in values {
                part.inputs
                    .insert((*name).into(), FaceInput::Number(*value));
            }
            HumanRecipeCheck::check(&face);
            human_face::paint(kind, &face)
                .unwrap_or_else(|error| panic!("{} {values:?} seed {seed}: {error}", kind.name()))
        };
        for seed in 0..6 {
            for (name, min, max) in &numbers {
                let low = with(seed, &[(name, *min)]);
                let high = with(seed, &[(name, *max)]);
                assert_ne!(low, high, "{} {name}", kind.name());
            }
            let all_low: Vec<_> = numbers.iter().map(|(name, min, _)| (*name, *min)).collect();
            let all_high: Vec<_> = numbers.iter().map(|(name, _, max)| (*name, *max)).collect();
            with(seed, &all_low);
            with(seed, &all_high);
        }
    }
}

/// The recipe validator accepts each face that these tests paint.
struct HumanRecipeCheck;

impl HumanRecipeCheck {
    fn check(face: &Face) {
        let mut recipe = human_core::HumanRecipe::from_json(
            r#"{"format":"bevy-human","packages":[{"id":"a.pack","revision":"r1"}],"model":"a.pack/models/base"}"#,
        )
        .expect("recipe")
        .into_recipe();
        recipe.face = face.clone();
        recipe.validate().expect("valid face");
    }
}

/// One face seed gives all three parts. The eye colour must not follow from the hair
/// colour, and the lashes and the brows must have related tones. The programs get
/// this from the names of their random streams: the iris has its own name, and the
/// lashes and the brows share one name.
#[test]
fn one_seed_gives_a_free_eye_colour_and_related_lashes_and_brows() {
    /// Mean red value of the opaque pixels: low for dark hair, high for light hair.
    fn tone(image: &human_face::FaceImage) -> f32 {
        let (mut sum, mut count) = (0.0, 0.0);
        for pixel in image.rgba.as_chunks::<4>().0 {
            if pixel[3] > 128 {
                sum += f32::from(pixel[0]);
                count += 1.0;
            }
        }
        sum / count
    }
    struct Sample {
        brown_eyes: bool,
        blue_eyes: bool,
        brow: f32,
        lash: f32,
    }
    let samples: Vec<Sample> = (0..48)
        .map(|seed| {
            let face = Face {
                seed,
                ..Face::default()
            };
            let eye = human_face::paint(FaceKind::Eyes, &face).expect("eyes");
            // A pixel of the iris ring, 28 pixels from the centre.
            let at = ((128 * 256 + 156) * 4) as usize;
            let (red, blue) = (i32::from(eye.rgba[at]), i32::from(eye.rgba[at + 2]));
            Sample {
                brown_eyes: red > blue + 30,
                blue_eyes: blue > red + 20,
                brow: tone(&human_face::paint(FaceKind::Eyebrows, &face).expect("brows")),
                lash: tone(&human_face::paint(FaceKind::Lashes, &face).expect("lashes")),
            }
        })
        .collect();
    // Dark brows and light brows occur with brown eyes, and also with blue eyes.
    for eyes in [
        |sample: &Sample| sample.brown_eyes,
        |sample: &Sample| sample.blue_eyes,
    ] {
        let brows: Vec<f32> = samples
            .iter()
            .filter(|sample| eyes(sample))
            .map(|s| s.brow)
            .collect();
        assert!(brows.len() >= 6, "{} seeds", brows.len());
        assert!(brows.iter().any(|tone| *tone < 45.0), "no dark brows");
        assert!(brows.iter().any(|tone| *tone > 100.0), "no light brows");
    }
    // The lashes of the lightest brows are lighter than the lashes of the darkest brows.
    let mut by_brow: Vec<&Sample> = samples.iter().collect();
    by_brow.sort_by(|a, b| a.brow.total_cmp(&b.brow));
    let darkest = by_brow[..8].iter().map(|s| s.lash).fold(0.0, f32::max);
    let lightest = by_brow[40..]
        .iter()
        .map(|s| s.lash)
        .fold(f32::MAX, f32::min);
    assert!(lightest > darkest + 10.0, "{lightest} {darkest}");
}

/// The teeth mesh cuts out the transparent pixels of the image, and it uses fixed rows
/// for the tips. The tongue image is opaque: its mesh covers the whole image.
#[test]
fn the_teeth_image_has_a_cut_out_and_the_tongue_image_is_opaque() {
    for seed in [0, 7, 31] {
        let mut face = Face {
            seed,
            ..Face::default()
        };
        let teeth = human_face::paint(FaceKind::Teeth, &face).expect("teeth");
        let alpha = |x: u32, y: u32| teeth.rgba[((y * teeth.width + x) * 4 + 3) as usize];
        // Each pixel is fully opaque or fully transparent: a cut-out needs no blending.
        assert!(
            teeth
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 0 || pixel[3] == 255)
        );
        for x in 0..teeth.width {
            // Gum at the top and at the bottom; nothing between the two rows of crowns.
            assert_eq!((alpha(x, 2), alpha(x, 125)), (255, 255), "column {x}");
            for y in 60..68 {
                assert_eq!(alpha(x, y), 0, "column {x} row {y}");
            }
        }
        // The mesh has the biting edge of the upper arch between the rows 58 and 59,
        // and the biting edge of the lower arch between the rows 68 and 69. The middle
        // of each crown is opaque there. Between two crowns the end is cut out.
        for tooth in 0..8 {
            let middle = 16 + tooth * 32;
            for y in [50, 58, 59, 68, 69, 78] {
                assert_eq!(alpha(middle, y), 255, "tooth {tooth} row {y}");
            }
        }
        for boundary in 1..8 {
            assert_eq!(alpha(boundary * 32, 58), 0, "boundary {boundary}");
        }

        let tongue = human_face::paint(FaceKind::Tongue, &face).expect("tongue");
        assert!(
            tongue
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );

        // A tint is the tooth colour: more blue than the rolled ivory.
        let crown = ((50 * 256 + 240) * 4) as usize;
        let rolled = teeth.rgba[crown + 2];
        face.teeth
            .inputs
            .insert("tint".into(), FaceInput::Color("#d0e0ff".into()));
        let tinted = human_face::paint(FaceKind::Teeth, &face).expect("tinted teeth");
        assert!(tinted.rgba[crown + 2] > rolled);
    }
}

/// The eyes and lashes retain their bytes from release 0.2.0.
#[test]
fn the_eyes_and_lashes_of_release_0_2_0_keep_their_bytes() {
    const KINDS: [FaceKind; 2] = [FaceKind::Eyes, FaceKind::Lashes];
    let digest = |kind: FaceKind, face: &Face| {
        let image = human_face::paint(kind, face).expect("image");
        ContentDigest::of(&image.rgba).to_string()
    };
    let by_seed = [
        (
            0,
            [
                "24150c506bb5eb4c99df41cf072209491434974b8e83f60c22ed1ee6b20fde5f",
                "48a3c81b3746f016526472c6e62631365d570626c616c6a9cf8cbd8a5d22fbed",
            ],
        ),
        (
            7,
            [
                "215a64742895e52244d757da822c50d9cdc0f9f0b5f9c3abc75cf8278911981e",
                "b0a9644d3ad7886cbe17f6691b1192a4071db5b69192477f56483d1d5b7ecbc9",
            ],
        ),
        (
            4_000_000_000,
            [
                "8583bca2023b26e9296788fba11a712d483df514b63ece8fc9c6eaa89d8c0a34",
                "6483afa8c239f7d4702fa2e6eb72768fd56458d6a71b630293493d4294396555",
            ],
        ),
    ];
    for (seed, expected) in by_seed {
        let face = Face {
            seed,
            ..Face::default()
        };
        for (kind, expected) in KINDS.into_iter().zip(expected) {
            assert_eq!(digest(kind, &face), expected, "{} seed {seed}", kind.name());
        }
    }
    // With inputs of each kind.
    let mut face = Face {
        seed: 3,
        ..Face::default()
    };
    let color = |text: &str| FaceInput::Color(text.into());
    face.eyes.inputs.insert("iris".into(), color("#2f6fd0"));
    face.eyes
        .inputs
        .insert("pupil".into(), FaceInput::Number(0.5));
    face.lashes
        .inputs
        .insert("length".into(), FaceInput::Number(1.2));
    face.lashes.inputs.insert("tint".into(), color("#402010"));
    let expected = [
        "223ee9da1cb777bdd731be715d41afb1d8a3b25366b4954b46f0126da56a3db7",
        "4dff694e8126c6e3cdfccb22182f275971a85ce6762608ad32f590ef823453e5",
    ];
    for (kind, expected) in KINDS.into_iter().zip(expected) {
        assert_eq!(digest(kind, &face), expected, "{} with inputs", kind.name());
    }
}

#[test]
fn brow_images_are_stable_across_seeds_and_explicit_controls() {
    let mut face = Face::default();
    let expected = [
        (
            0,
            "6d48829e4bb28f9dc3555c83bc2c52c56743e1d82869c6ebcdfeb6e080c9c5c6",
        ),
        (
            7,
            "73a8bce2cf5a089e972c81edb2dbae2cbbe0e6cb407c4c5f085dd3e37cab4575",
        ),
        (
            4_000_000_000,
            "42a29355d751152b19c0ebbd4ff1428086baae93e7fdcb9a0c0d0afe16d8a0e8",
        ),
        (
            11,
            "c6a30678be9216ec8b17d27190d835302151f8f78645538b0e12fd15b6405dcb",
        ),
    ];
    for (seed, hash) in expected {
        face.seed = seed;
        if seed == 11 {
            face.seed = 3;
            face.eyebrows.seed = Some(seed);
            face.eyebrows
                .inputs
                .insert("arch".into(), FaceInput::Number(0.3));
        }
        let image = human_face::paint(FaceKind::Eyebrows, &face).unwrap();
        assert_eq!(
            ContentDigest::of(&image.rgba).to_string(),
            hash,
            "seed {seed}"
        );
    }
}

#[test]
fn brow_regions_have_soft_edges_relief_and_directional_highlights() {
    let kind = FaceKind::Eyebrows;
    let regions = human_face::program_regions(kind.name(), program(kind)).unwrap();
    assert_eq!(
        regions,
        [
            ("roots".to_owned(), [2048, 384]),
            ("clusters".to_owned(), [1024, 256]),
            ("fine_hairs".to_owned(), [1024, 64]),
        ]
    );
    let mut face = Face::default();
    let image = human_face::paint(kind, &face).unwrap();
    let (width, height) = ATLAS;
    assert_eq!((image.width, image.height), ATLAS);
    let pixels = image.rgba.as_chunks::<4>().0;
    let normals = image.normal.as_ref().unwrap().as_chunks::<4>().0;
    let surface = image.maps.surface.as_ref().unwrap().as_chunks::<4>().0;
    let flow = image.maps.anisotropy.as_ref().unwrap().as_chunks::<4>().0;
    for (name, first, last) in [
        ("roots", 0, 192),
        ("clusters", 192, 448),
        ("fine_hairs", 448, height),
    ] {
        let rows = (first * width) as usize..(last * width) as usize;
        assert!(pixels[rows.clone()].iter().any(|p| p[3] == 0), "{name}");
        assert!(
            pixels[rows.clone()]
                .iter()
                .any(|p| (60..210).contains(&p[3])),
            "{name}"
        );
        assert!(
            rows.clone()
                .any(|i| pixels[i][3] > 80 && normals[i][0..2] != [128, 128]),
            "{name}"
        );
        assert!(
            rows.clone()
                .any(|i| pixels[i][3] > 80 && surface[i][0] < 250 && surface[i][1] < 204),
            "{name}"
        );
        assert!(
            rows.clone().any(|i| pixels[i][3] > 80 && flow[i][2] > 90),
            "{name}"
        );
    }
    // Tint only affects the colour of the same hairs.
    face.eyebrows
        .inputs
        .insert("tint".into(), FaceInput::Color("#782611".into()));
    let tinted = human_face::paint(kind, &face).unwrap();
    assert!(tinted.rgba != image.rgba);
    assert!(tinted.normal == image.normal);
    assert!(tinted.maps == image.maps);
    assert!(
        tinted
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(pixels)
            .all(|(a, b)| a[3] == b[3])
    );
}

/// Each part publishes the material maps of its surface: a wet eye, hairs with
/// stretched highlights, wet teeth that let light through their edges, a wet tongue.
#[test]
fn each_part_has_the_material_maps_of_its_surface() {
    use human_face::MapKind::*;
    let face = Face::default();
    let expected: [(FaceKind, &[human_face::MapKind]); 5] = [
        (
            FaceKind::Eyes,
            &[Ao, Roughness, Clearcoat, ClearcoatRoughness],
        ),
        (FaceKind::Lashes, &[Anisotropy]),
        (FaceKind::Eyebrows, &[Ao, Roughness, Anisotropy]),
        (
            FaceKind::Teeth,
            &[Ao, Roughness, Clearcoat, Subsurface, Thickness],
        ),
        (FaceKind::Tongue, &[Ao, Roughness, Clearcoat]),
    ];
    for (kind, kinds) in expected {
        let image = human_face::paint(kind, &face).expect("image");
        assert_eq!(
            image.maps.kinds,
            kinds.iter().copied().collect(),
            "{}",
            kind.name()
        );
        for (_, packed) in image.maps.images() {
            assert_eq!(packed.len(), image.rgba.len(), "{}", kind.name());
        }
    }
}

//! The painted images of the compiled programs, and the recipe inputs.
#![cfg(feature = "ips")]

use human_core::{
    ErrorCode,
    face::FaceKind,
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
        (FaceKind::Eyebrows, (256, 96)),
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

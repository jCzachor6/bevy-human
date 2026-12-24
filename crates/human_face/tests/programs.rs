//! The painted images of the compiled programs, and the recipe inputs.
#![cfg(feature = "ips")]

use human_core::{
    ErrorCode,
    face::{FaceKind, program, strands},
    recipe::{Face, FaceInput},
};

#[test]
fn each_part_paints_the_same_image_for_the_same_seed() {
    let mut face = Face {
        seed: 7,
        ..Face::default()
    };
    for (kind, size) in [
        (FaceKind::Eyes, (1024, 1024)),
        (FaceKind::Lashes, strands::ATLAS),
        (FaceKind::Eyebrows, strands::ATLAS),
        (FaceKind::Teeth, (512, 256)),
        (FaceKind::Tongue, (128, 256)),
    ] {
        let first = human_face::paint(kind, &face).expect("image");
        assert_eq!((first.width, first.height), size);
        assert_eq!(first.rgba.len(), (size.0 * size.1 * 4) as usize);
        assert_eq!(first, human_face::paint(kind, &face).expect("image"));
        assert!(first.png().expect("png").starts_with(b"\x89PNG"));
    }
    // Another seed gives another eye; a part seed overrides the face seed. The variety of the
    // brows is in their mesh, so all of them share one image.
    let paint = |kind, face: &Face| human_face::paint(kind, face).expect("image");
    let before = [FaceKind::Eyes, FaceKind::Eyebrows].map(|kind| paint(kind, &face));
    face.eyes.seed = Some(8);
    face.eyebrows.seed = Some(8);
    assert_ne!(before[0], paint(FaceKind::Eyes, &face));
    assert_eq!(before[1], paint(FaceKind::Eyebrows, &face));
}

#[test]
fn inputs_change_the_image_and_a_wrong_input_is_an_error() {
    let mut face = Face::default();
    face.eyes
        .inputs
        .insert("iris".into(), FaceInput::Color("#2f6fd0".into()));
    let blue = human_face::paint(FaceKind::Eyes, &face).expect("image");
    // The iris is blue in the middle between the collarette and the limbus.
    let pixel = ((512 * 1024 + 512 + 190) * 4) as usize;
    assert!(blue.rgba[pixel + 2] > blue.rgba[pixel]);
    // The image is opaque, and its centre is the dark pupil.
    let (pixels, rest) = blue.rgba.as_chunks::<4>();
    assert!(rest.is_empty() && pixels.iter().all(|pixel| pixel[3] == 255));
    let centre = ((512 * 1024 + 512) * 4) as usize;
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
            .painted_inputs()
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

/// The seeds give eyes of every natural colour.
#[test]
fn the_seeds_give_brown_and_light_eyes() {
    let kinds: Vec<(bool, bool)> = (0..48)
        .map(|seed| {
            let face = Face {
                seed,
                ..Face::default()
            };
            let eye = human_face::paint(FaceKind::Eyes, &face).expect("eyes");
            // Between the collarette and the limbus.
            let at = ((512 * 1024 + 512 + 190) * 4) as usize;
            let (red, blue) = (i32::from(eye.rgba[at]), i32::from(eye.rgba[at + 2]));
            (red > blue + 30, blue > red + 10)
        })
        .collect();
    let brown = kinds.iter().filter(|(brown, _)| *brown).count();
    let blue = kinds.iter().filter(|(_, blue)| *blue).count();
    assert!(brown > 12 && blue > 2, "{brown} brown, {blue} blue");
}

/// The meshes of the teeth and of the tongue are solid, so their images are opaque. The mouth is dark at its
/// back in any light, because the image and the occlusion map of the teeth have this shade.
#[test]
fn the_images_of_the_mouth_are_opaque_and_the_molars_lie_in_the_dark() {
    for seed in [0, 7, 31] {
        let mut face = Face {
            seed,
            ..Face::default()
        };
        let teeth = human_face::paint(FaceKind::Teeth, &face).expect("teeth");
        assert!(teeth.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        let at = |x: u32, y: u32| {
            let first = ((y * teeth.width + x) * 4) as usize;
            [0, 1, 2].map(|k| u32::from(teeth.rgba[first + k]))
        };
        for arch in [0, 128] {
            // The cells from the first incisor at the right edge to the last molar. The first
            // channel of the surface is the occlusion.
            let surface = teeth.maps.surface.as_ref().expect("an occlusion map");
            let light: Vec<u32> = (0..7)
                .map(|tooth| {
                    let (x, y) = (480 - 64 * tooth, arch + 80);
                    let open = surface[((y * teeth.width + x) * 4) as usize];
                    at(x, y).iter().sum::<u32>() * u32::from(open) / 255
                })
                .collect();
            assert!(light.is_sorted_by(|a, b| a > b), "{light:?}");
            assert!(light[0] > 5 * light[6], "{light:?}");
            let [red, green, _] = at(32, arch + 60);
            assert!(red > green + 20, "the first column is the gum");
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
        let crown = ((80 * teeth.width + 480) * 4) as usize;
        let rolled = teeth.rgba[crown + 2];
        face.teeth
            .inputs
            .insert("tint".into(), FaceInput::Color("#d0e0ff".into()));
        let tinted = human_face::paint(FaceKind::Teeth, &face).expect("tinted teeth");
        assert!(tinted.rgba[crown + 2] > rolled);
    }
}

/// The geometry reads the hairs and the crowns from the tables of `human_core`, without a runtime. The
/// tables must be what the programs list on this machine.
#[test]
fn the_tables_of_the_geometry_are_the_lists_of_the_programs() {
    for (kind, table) in [
        (
            FaceKind::Lashes,
            include_str!("../../human_core/programs/lashes.hairs"),
        ),
        (
            FaceKind::Eyebrows,
            include_str!("../../human_core/programs/eyebrows.hairs"),
        ),
        (
            FaceKind::Teeth,
            include_str!("../../human_core/programs/teeth.shapes"),
        ),
    ] {
        let program = infinite_props::Program::load(program(kind)).expect("program");
        let mut lines = table.lines();
        for seed in 0..strands::VARIANTS as u32 {
            let lists = program
                .generate(&infinite_props::Request::seed(seed))
                .expect("lists")
                .outputs;
            let rows = |name: &str| -> Vec<String> {
                let list = lists.iter().find(|list| list.name == name).expect("list");
                let row = |values: &[f32]| values.iter().map(f32::to_string).collect::<Vec<_>>();
                list.elements().map(|e| row(e).join(" ")).collect()
            };
            for list in &lists {
                let Some(title) = list.name.strip_suffix("roots") else {
                    if list.name.ends_with("shapes") {
                        continue;
                    }
                    assert_eq!(lines.next(), Some(format!("{} {seed}", list.name).as_str()));
                    for row in rows(&list.name) {
                        assert_eq!(lines.next(), Some(row.as_str()));
                    }
                    continue;
                };
                let name = if title.is_empty() {
                    "hairs"
                } else {
                    title.trim_end_matches('_')
                };
                assert_eq!(lines.next(), Some(format!("{name} {seed}").as_str()));
                let shapes = rows(&format!("{title}shapes"));
                for (root, shape) in rows(&list.name).iter().zip(shapes) {
                    assert_eq!(lines.next(), Some(format!("{root} {shape}").as_str()));
                }
            }
        }
        assert_eq!(lines.next(), None, "{}", kind.name());
    }
}

/// The tint colours the hairs and the bed below them, except the hairs that are gray.
#[test]
fn a_tint_reaches_all_hairs_but_the_gray_ones() {
    let mut face = Face::default();
    let mut paint = |kind: FaceKind, tint: &str| {
        let part = if kind == FaceKind::Lashes {
            &mut face.lashes
        } else {
            &mut face.eyebrows
        };
        part.inputs
            .insert("tint".into(), FaceInput::Color(tint.into()));
        human_face::paint(kind, &face).expect("image")
    };
    let row = |image: &human_face::FaceImage, row: usize| {
        let at = ((256 + row * 32 + 16) * image.width as usize + 400) * 4;
        <[u8; 4]>::try_from(&image.rgba[at..at + 4]).unwrap()
    };
    for kind in [FaceKind::Lashes, FaceKind::Eyebrows] {
        let (red, blue) = (paint(kind, "#782611"), paint(kind, "#112678"));
        for i in 0..8 {
            let ([r, _, b, a], [s, _, c, d]) = (row(&red, i), row(&blue, i));
            assert!(
                r > b && s < c && a == 255 && d == 255,
                "{} {i}",
                kind.name()
            );
        }
        // The hairs fade in at the root and out at the tip.
        let edge = |x: usize| red.rgba[(272 * red.width as usize + x) * 4 + 3];
        assert!(edge(0) < 40 && edge(1020) < 40);
    }
    let (red, blue) = (
        paint(FaceKind::Eyebrows, "#782611"),
        paint(FaceKind::Eyebrows, "#112678"),
    );
    // Half of the hairs are gray, then all of them.
    for (gray, rows) in [(0.5, 4), (1.0, 8)] {
        let [red, blue] = ["#782611", "#112678"].map(|tint| {
            let mut face = Face::default();
            for (name, value) in [
                ("tint", FaceInput::Color(tint.into())),
                ("gray", FaceInput::Number(gray)),
            ] {
                face.eyebrows.inputs.insert(name.into(), value);
            }
            human_face::paint(FaceKind::Eyebrows, &face).expect("image")
        });
        let same = (0..8).filter(|i| row(&red, *i) == row(&blue, *i));
        assert_eq!(same.count(), rows);
    }
    // The bed has the same hairs in another colour.
    let cover = |image: &human_face::FaceImage| -> Vec<u8> {
        image.rgba[..1024 * 256 * 4]
            .iter()
            .skip(3)
            .step_by(4)
            .copied()
            .collect()
    };
    assert_eq!(cover(&red), cover(&blue));
    assert!(cover(&red).iter().any(|a| *a > 200) && cover(&red).contains(&0));
}

/// Each part publishes the material maps of its surface: wet teeth that let light through
/// their edges, a wet tongue.
#[test]
fn each_part_has_the_material_maps_of_its_surface() {
    use human_face::MapKind::*;
    let face = Face::default();
    let expected: [(FaceKind, &[human_face::MapKind]); 5] = [
        // The shader of the eye knows where the cornea is.
        (FaceKind::Eyes, &[]),
        // The shader of the hairs knows their direction.
        (FaceKind::Lashes, &[]),
        (FaceKind::Eyebrows, &[]),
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

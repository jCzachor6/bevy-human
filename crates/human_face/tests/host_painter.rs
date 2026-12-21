//! A painter of the host in place of the embedded runtime. This file has one test:
//! a painter is set one time for the process.

use human_core::{
    ErrorCode,
    face::{FaceKind, eyebrows::BrowShape, program, program_digest},
    recipe::{Face, FaceInput},
};
use human_face::{PaintInput, PaintJob, Painted, Painter};
use std::sync::Mutex;

/// One recorded job: name, program length, seed, inputs.
type Seen = (String, usize, u32, Vec<(String, PaintInput)>);

static JOBS: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

/// Records each job and returns a small image. The seed selects a fault.
struct Recorder;

impl Painter for Recorder {
    fn run(&self, job: &PaintJob<'_>) -> Result<Painted, String> {
        let kind = FaceKind::ALL
            .into_iter()
            .find(|kind| kind.name() == job.name)
            .ok_or("an unknown part")?;
        assert_eq!(job.program, program(kind));
        assert_eq!(job.digest, program_digest(kind));
        if kind == FaceKind::Eyebrows {
            let mesh = job.mesh.expect("the brow program needs its mesh");
            let names: Vec<_> = mesh.regions.iter().map(|region| region.name).collect();
            assert_eq!(names, ["roots", "clusters", "fine_hairs"]);
            assert!(
                mesh.regions
                    .iter()
                    .all(|region| !region.triangles.is_empty())
            );
        } else {
            assert!(job.mesh.is_none());
        }
        JOBS.lock().unwrap().push((
            job.name.into(),
            job.program.len(),
            job.seed,
            job.inputs
                .iter()
                .map(|(name, value)| ((*name).into(), *value))
                .collect(),
        ));
        match job.seed {
            90 => Err("the host has no runtime".into()),
            // An image with too few bytes.
            91 => Ok(Painted {
                width: 2,
                height: 2,
                rgba: vec![0; 15],
                normal: None,
                maps: Vec::new(),
            }),
            // A normal image of another size.
            92 => Ok(Painted {
                width: 2,
                height: 2,
                rgba: vec![0; 16],
                normal: Some(vec![0; 4]),
                maps: Vec::new(),
            }),
            93 => Ok(Painted {
                width: 0,
                height: 0,
                rgba: Vec::new(),
                normal: None,
                maps: Vec::new(),
            }),
            seed => Ok(Painted {
                width: 2,
                height: 1,
                rgba: vec![seed as u8; 8],
                normal: Some(vec![128; 8]),
                maps: Vec::new(),
            }),
        }
    }
}

#[test]
fn the_host_painter_gets_each_job_and_its_faults_are_errors() {
    assert!(human_face::set_painter(Box::new(Recorder)));
    assert!(!human_face::set_painter(Box::new(Recorder)));

    let mut face = Face {
        seed: 5,
        ..Face::default()
    };
    face.eyes
        .inputs
        .insert("pupil".into(), FaceInput::Number(0.25));
    face.eyes
        .inputs
        .insert("iris".into(), FaceInput::Color("#102030".into()));
    face.teeth.seed = Some(6);
    let eyes = human_face::paint(FaceKind::Eyes, &face).expect("eyes");
    assert_eq!((eyes.width, eyes.height, eyes.rgba), (2, 1, vec![5; 8]));
    let teeth = human_face::paint(FaceKind::Teeth, &face).expect("teeth");
    assert_eq!(teeth.rgba, vec![6; 8]);
    assert_eq!(
        *JOBS.lock().unwrap(),
        [
            (
                "eyes".to_owned(),
                program(FaceKind::Eyes).len(),
                5,
                vec![
                    ("iris".to_owned(), PaintInput::Color([16, 32, 48, 255])),
                    ("pupil".to_owned(), PaintInput::Number(0.25)),
                ],
            ),
            (
                "teeth".to_owned(),
                program(FaceKind::Teeth).len(),
                6,
                Vec::new(),
            ),
        ]
    );

    // The host gets the same shape as the geometry, including the rolled arch.
    face.eyebrows.seed = Some(12);
    face.eyebrows
        .inputs
        .insert("thickness".into(), FaceInput::Number(1.25));
    face.eyebrows
        .inputs
        .insert("tint".into(), FaceInput::Color("#102030".into()));
    let brows = human_face::paint(FaceKind::Eyebrows, &face).expect("brows");
    assert_eq!(brows.normal, Some(vec![128; 8]));
    assert_eq!(
        JOBS.lock().unwrap().last().unwrap(),
        &(
            "eyebrows".to_owned(),
            program(FaceKind::Eyebrows).len(),
            12,
            vec![
                ("tint".to_owned(), PaintInput::Color([16, 32, 48, 255])),
                ("thickness".to_owned(), PaintInput::Number(1.25)),
                (
                    "arch".to_owned(),
                    PaintInput::Number(BrowShape::from_face(&face).arch)
                ),
            ],
        )
    );

    // Lash tiles need the same length and fullness as the fitted strips.
    face.lashes
        .inputs
        .insert("length".into(), FaceInput::Number(0.7));
    let lashes = human_core::face::lashes::LashShape::from_face(&face);
    human_face::paint(FaceKind::Lashes, &face).unwrap();
    assert_eq!(
        JOBS.lock().unwrap().last().unwrap().3,
        vec![
            ("length".to_owned(), PaintInput::Number(0.7)),
            ("fullness".to_owned(), PaintInput::Number(lashes.fullness)),
        ]
    );

    // An input that the part does not have is refused before the painter runs.
    let jobs = JOBS.lock().unwrap().len();
    face.tongue
        .inputs
        .insert("pupil".into(), FaceInput::Number(0.5));
    let error = human_face::paint(FaceKind::Tongue, &face).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanUnknownControl);
    assert_eq!(error.pointer, "/face/tongue/inputs/pupil");
    assert_eq!(JOBS.lock().unwrap().len(), jobs);
    face.eyebrows
        .inputs
        .insert("thickness".into(), FaceInput::Number(1.6));
    let error = human_face::paint(FaceKind::Eyebrows, &face).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanRange);
    assert_eq!(error.pointer, "/face/eyebrows/inputs/thickness");
    assert_eq!(JOBS.lock().unwrap().len(), jobs);

    // A fault of the painter is an error at the part.
    for (seed, text) in [
        (90, "the host has no runtime"),
        (91, "wrong size"),
        (92, "wrong size"),
        (93, "wrong size"),
    ] {
        face.lashes.seed = Some(seed);
        let error = human_face::paint(FaceKind::Lashes, &face).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanInfrastructure, "{seed}");
        assert_eq!(error.pointer, "/face/lashes");
        assert!(
            error.message.starts_with("the lashes program failed: ")
                && error.message.contains(text),
            "{}",
            error.message
        );
    }
}

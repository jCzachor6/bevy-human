//! The embedded Infinite Props runtime.

use crate::{PaintInput, PaintJob, Painted};
use human_core::ContentDigest;
use infinite_props::{InputValue, Program, Request};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// Each program is loaded one time and kept by its digest. The runtime generates one
/// request of a program at a time and queues the others; different programs generate
/// at the same time.
fn loaded(job: &PaintJob<'_>) -> Result<Arc<Program>, String> {
    static PROGRAMS: Mutex<BTreeMap<ContentDigest, Arc<Program>>> = Mutex::new(BTreeMap::new());
    let mut programs = PROGRAMS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(program) = programs.get(&job.digest) {
        return Ok(Arc::clone(program));
    }
    let program = Arc::new(
        Program::load(job.program).map_err(|error| format!("cannot load the program: {error}"))?,
    );
    programs.insert(job.digest, Arc::clone(&program));
    Ok(program)
}

pub(crate) fn run(job: &PaintJob<'_>) -> Result<Painted, String> {
    let program = loaded(job)?;
    let mut request = Request::seed(job.seed);
    for (name, value) in job.inputs {
        let declared = program
            .input(name)
            .ok_or_else(|| format!("the program has no input `{name}`"))?;
        let value = match (declared.default, value) {
            (InputValue::Color(_), PaintInput::Color(color)) => InputValue::Color(*color),
            (InputValue::F32(_), PaintInput::Number(number)) => InputValue::F32(*number),
            _ => return Err(format!("the input `{name}` is of another kind")),
        };
        request = request.input(*name, value);
    }
    if let Some(steps) = job.work_limit {
        request = request.work_limit(steps);
    }
    let generated = program
        .generate(&request)
        .map_err(|error| error.to_string())?;
    let normal = generated.normal().map(|image| image.rgba.clone());
    Ok(Painted {
        width: generated.width,
        height: generated.height,
        rgba: generated.rgba,
        normal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::face::{FaceKind, InputKind, program, program_digest};

    /// The recipe validator reads the inputs from a table in `human_core`. The table
    /// and the compiled programs must agree on each name and kind, in order.
    #[test]
    fn the_input_table_of_the_validator_agrees_with_the_programs() {
        for kind in FaceKind::ALL {
            let job = PaintJob {
                name: kind.name(),
                program: program(kind),
                digest: program_digest(kind),
                seed: 0,
                inputs: &[],
                work_limit: None,
            };
            let program = loaded(&job).expect("program");
            let declared: Vec<(&str, bool)> = program
                .inputs()
                .iter()
                .map(|input| {
                    assert!(
                        matches!(input.default, InputValue::Color(_) | InputValue::F32(_)),
                        "{}: the input {} is not a colour or a float",
                        kind.name(),
                        input.name
                    );
                    (
                        input.name.as_str(),
                        matches!(input.default, InputValue::Color(_)),
                    )
                })
                .collect();
            let table: Vec<(&str, bool)> = kind
                .inputs()
                .iter()
                .map(|(name, expected)| (*name, *expected == InputKind::Color))
                .collect();
            assert_eq!(declared, table, "{}", kind.name());
        }
    }

    /// The painter gives each skin program the tone, the side, the age and the inputs
    /// of its layer, and puts its image on the canvas of its region. The compiled
    /// programs must declare these inputs and paint these rows.
    #[test]
    fn the_skin_programs_agree_with_the_table() {
        use human_core::skin::{BAND_OVERLAP, COMMON_INPUTS, LAYERS, TONE};
        let job = |name: &'static str, bytes: &'static [u8]| PaintJob {
            name,
            program: bytes,
            digest: ContentDigest::of(bytes),
            seed: 1,
            inputs: &[],
            work_limit: Some(1_000_000_000),
        };
        // For each input: its name, and whether it is a colour.
        let declared = |job: &PaintJob<'_>| -> BTreeMap<String, bool> {
            loaded(job)
                .expect("program")
                .inputs()
                .iter()
                .map(|input| {
                    assert!(
                        matches!(input.default, InputValue::Color(_) | InputValue::F32(_)),
                        "{}: the input {} is not a colour or a float",
                        job.name,
                        input.name
                    );
                    (
                        input.name.clone(),
                        matches!(input.default, InputValue::Color(_)),
                    )
                })
                .collect()
        };
        let tone = job("tone", TONE);
        assert_eq!(declared(&tone), BTreeMap::from([("tone".into(), true)]));
        let image = run(&tone).expect("tone");
        assert_eq!((image.width, image.height, image.rgba[3]), (1, 1, 255));
        assert_eq!(COMMON_INPUTS, ["tone", "side", "age"]);
        for (index, layer) in LAYERS.iter().enumerate() {
            let mut expected = BTreeMap::from([
                ("tone".to_string(), true),
                ("side".to_string(), false),
                ("age".to_string(), false),
            ]);
            for (name, kind) in layer.inputs {
                expected.insert((*name).into(), *kind == InputKind::Color);
            }
            for (place, program) in layer.programs.iter().enumerate() {
                let job = job(program.name, program.bytes);
                assert_eq!(declared(&job), expected, "{}", program.name);
                let image = run(&job).expect(program.name);
                let (width, height) = program.region.size();
                assert_eq!(image.width, width, "{}", program.name);
                let end = program.top + image.height;
                // A band paints to the middle of the rows that it shares with the next
                // band, or to the end of its canvas.
                match layer.programs[place + 1..]
                    .iter()
                    .find(|next| next.region == program.region)
                {
                    Some(next) => assert!(
                        end >= next.top + BAND_OVERLAP / 2 && end <= height,
                        "{}",
                        program.name
                    ),
                    None => assert_eq!(end, height, "{}", program.name),
                }
                if let Some(normal) = &image.normal {
                    assert_eq!(normal.len(), image.rgba.len(), "{}", program.name);
                    assert!(normal.chunks(4).all(|pixel| pixel[3] == 255));
                }
                // The base has no gap.
                if index == 0 {
                    assert!(
                        image.rgba.chunks(4).all(|pixel| pixel[3] == 255),
                        "{}: the base is not opaque",
                        program.name
                    );
                }
            }
        }
    }

    /// The runtime refuses an input that the program does not declare, and a value of
    /// another kind. A program is loaded one time.
    #[test]
    fn a_job_with_a_wrong_input_fails_and_a_program_is_loaded_one_time() {
        let kind = FaceKind::Eyes;
        let job = |inputs: &'static [(&'static str, PaintInput)]| PaintJob {
            name: kind.name(),
            program: program(kind),
            digest: program_digest(kind),
            seed: 3,
            inputs,
            work_limit: None,
        };
        assert!(Arc::ptr_eq(
            &loaded(&job(&[])).unwrap(),
            &loaded(&job(&[])).unwrap()
        ));
        let image = run(&job(&[("pupil", PaintInput::Number(0.5))])).expect("image");
        assert_eq!((image.width, image.height), (256, 256));
        assert_eq!(image.rgba.len(), 256 * 256 * 4);
        assert_eq!(image.normal, None);
        let unknown = run(&job(&[("colour", PaintInput::Number(1.0))])).unwrap_err();
        assert!(unknown.contains("no input `colour`"), "{unknown}");
        let kind_error = run(&job(&[("pupil", PaintInput::Color([0, 0, 0, 255]))])).unwrap_err();
        assert!(kind_error.contains("another kind"), "{kind_error}");
        // A work limit that is too small stops the run.
        let mut small = job(&[]);
        small.work_limit = Some(10);
        assert!(run(&small).is_err());
    }
}

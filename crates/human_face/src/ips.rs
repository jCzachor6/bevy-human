//! The embedded programs on the Infinite Props runtime.

use crate::{FaceImage, failure, program};
use human_core::{
    ErrorCode, HumanError, HumanResult,
    face::{FaceKind, parse_color},
    recipe::FaceInput,
};
use infinite_props::{InputValue, Program, Request};
use std::{collections::BTreeMap, sync::OnceLock};

/// Each program is loaded one time. The runtime generates one request of a program
/// at a time and queues the others.
fn loaded(kind: FaceKind) -> HumanResult<&'static Program> {
    static PROGRAMS: [OnceLock<Result<Program, String>>; 3] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    PROGRAMS[kind as usize]
        .get_or_init(|| Program::load(program(kind)).map_err(|error| error.to_string()))
        .as_ref()
        .map_err(|error| failure(format!("cannot load the {} program: {error}", kind.name())))
}

pub(crate) fn paint(
    kind: FaceKind,
    seed: u32,
    inputs: &BTreeMap<String, FaceInput>,
) -> HumanResult<FaceImage> {
    let program = loaded(kind)?;
    let mut request = Request::seed(seed);
    // A validated recipe has only inputs of the part, with values of their kind. The
    // checks here keep a hand-made request and a changed program from a silent fault.
    for (name, value) in inputs {
        let pointer = format!("/face/{}/inputs/{name}", kind.name());
        let wrong = |code: ErrorCode, message: &str| HumanError::new(code, &pointer, message);
        let declared = program.input(name).ok_or_else(|| {
            wrong(
                ErrorCode::HumanUnknownControl,
                "the program of this part has no such input",
            )
        })?;
        let value = match (declared.default, value) {
            (InputValue::Color(_), FaceInput::Color(text)) => {
                let [red, green, blue] = parse_color(text)
                    .ok_or_else(|| wrong(ErrorCode::HumanRange, "expected a colour as #rrggbb"))?;
                InputValue::Color([red, green, blue, 255])
            }
            (InputValue::F32(_), FaceInput::Number(number)) if number.is_finite() => {
                InputValue::F32(*number as f32)
            }
            (InputValue::Color(_), _) => {
                return Err(wrong(ErrorCode::HumanRange, "expected a colour as #rrggbb"));
            }
            _ => return Err(wrong(ErrorCode::HumanRange, "expected a finite number")),
        };
        request = request.input(name.clone(), value);
    }
    let generated = program.generate(&request).map_err(|error| {
        HumanError::new(
            ErrorCode::HumanInfrastructure,
            format!("/face/{}", kind.name()),
            format!("the {} program failed: {error}", kind.name()),
        )
    })?;
    Ok(FaceImage {
        width: generated.width,
        height: generated.height,
        rgba: generated.rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::face::InputKind;

    /// The recipe validator reads the inputs from a table in `human_core`. The table
    /// and the compiled programs must agree on each name and kind, in order.
    #[test]
    fn the_input_table_of_the_validator_agrees_with_the_programs() {
        for kind in FaceKind::ALL {
            let program = loaded(kind).expect("program");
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
}

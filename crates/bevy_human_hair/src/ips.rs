//! Run a compiled hair program with the Infinite Props runtime. A program writes its
//! guide data as named root lists of points: each point is a pair of numbers.
use crate::error;
use human_core::{ErrorCode, HumanResult};
use infinite_props::{OutputKind, Program, Request};
use std::collections::BTreeMap;

/// The root lists of points that `program` writes for `seed`, by name.
pub fn point_lists(program: &[u8], seed: u32) -> HumanResult<BTreeMap<String, Vec<[f32; 2]>>> {
    let failed = |stage: &str, reason: String| {
        error(
            ErrorCode::HumanIncompatibleAsset,
            format!("the hair program could not {stage}: {reason}"),
        )
    };
    let program = Program::load(program).map_err(|e| failed("load", e.to_string()))?;
    let generated = program
        .generate(&Request::seed(seed))
        .map_err(|e| failed("run", e.to_string()))?;
    let mut lists = BTreeMap::new();
    for output in &generated.outputs {
        if output.owner == 0 && output.list && output.kind == OutputKind::Point {
            let points = output.elements().map(|pair| [pair[0], pair[1]]).collect();
            if lists.insert(output.name.clone(), points).is_some() {
                return Err(failed(
                    "be read",
                    format!("it writes the list `{}` twice", output.name),
                ));
            }
        }
    }
    Ok(lists)
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::face::{FaceKind, program};

    #[test]
    fn a_program_without_lists_runs_and_gives_none() {
        let pupil = program(FaceKind::Eyes);
        assert!(point_lists(pupil, 1289981416).unwrap().is_empty());
    }

    #[test]
    fn a_broken_program_gives_an_error_at_the_hair() {
        let error = point_lists(&program(FaceKind::Eyebrows)[..64], 1).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanIncompatibleAsset);
        assert_eq!(error.pointer, "/hair");
        assert!(error.message.starts_with("the hair program could not load"));
    }
}

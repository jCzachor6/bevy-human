//! Runs a pattern program with the embedded Infinite Props runtime.
use super::pattern::{Lists, error};
use human_core::HumanResult;
use infinite_props::{Generated, InputValue, OutputKind, Program, Request};

/// The seed of every program of the wardrobe.
const SEED: u32 = 1;

/// The lists and the images that a program writes for these inputs. The others keep their
/// defaults.
pub fn run(program: &[u8], inputs: &[(&str, f32)]) -> HumanResult<Generated> {
    let request = inputs
        .iter()
        .fold(Request::seed(SEED), |request, (name, value)| {
            request.input(*name, InputValue::F32(*value))
        });
    Program::load(program)
        .map_err(|e| error(format!("the pattern program could not load: {e}")))?
        .generate(&request)
        .map_err(|e| error(format!("the pattern program could not run: {e}")))
}

/// The lists of numbers that a program wrote.
pub fn lists(generated: &Generated) -> HumanResult<Lists> {
    let mut lists = Lists::new();
    for output in &generated.outputs {
        if output.owner != 0 || !output.list || output.kind == OutputKind::Part {
            continue;
        }
        let rows = output.elements().map(<[f32]>::to_vec).collect();
        if lists.insert(output.name.clone(), rows).is_some() {
            return Err(error(format!("the list `{}` is there twice", output.name)));
        }
    }
    Ok(lists)
}

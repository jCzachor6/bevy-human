//! Stills, turnaround sheets and films of generated humans. See `human_stage --help`.
use std::process::ExitCode;

fn main() -> ExitCode {
    match human_preview::stage::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

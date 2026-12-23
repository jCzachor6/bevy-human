//! Measures generated humans in named scenes. See `human_bench --help`.
use std::process::ExitCode;

fn main() -> ExitCode {
    match human_preview::bench::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

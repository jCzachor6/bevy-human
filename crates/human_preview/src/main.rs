use std::process::ExitCode;

fn main() -> ExitCode {
    match human_preview::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

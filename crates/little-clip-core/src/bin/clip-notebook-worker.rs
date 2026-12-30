//! Run the same bounded reader without starting a desktop executable.
fn main() -> std::process::ExitCode {
    if little_clip_core::notebook::run_worker_cli() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(2)
    }
}

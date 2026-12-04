// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    if let Some(exit_code) = api900_core::scripting::run_script_worker_if_requested() {
        return exit_code;
    }
    api900_lib::run();
    std::process::ExitCode::SUCCESS
}

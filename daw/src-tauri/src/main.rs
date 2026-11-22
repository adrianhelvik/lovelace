#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `analyze`, `render` and `export` run without a window.
    if let Some(code) = lovelace_daw_lib::run_command_line() {
        std::process::exit(code);
    }
    lovelace_daw_lib::run()
}

// A GUI program on Windows: no console window opens with it.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    std::process::exit(freefall_windows_app::main());
}

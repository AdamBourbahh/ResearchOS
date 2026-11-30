// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    researchos_lib::mark_process_start();
    researchos_lib::run();
}

// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args = projects_control_lib::Args::parse(std::env::args().skip(1));
    let code = projects_control_lib::run(args);
    std::process::exit(code);
}

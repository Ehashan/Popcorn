#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // platform-ok

fn main() {
    popcorn_lib::run();
}

//! The program. Everything is in the library, so that tests and picture tools can use it too.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(code) = tp_game::tools_without_window(&args) {
            std::process::exit(code);
        }
    }
    tp_game::run();
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // Headless stop mode: close managed Monitor 1 & Monitor 2 windows without opening any window.
    if args.iter().any(|a| a.eq_ignore_ascii_case("--stop")) {
        let cfg = queue_display_macro::config::load_config();
        let res = queue_display_macro::execute_stop_pipeline(&cfg);
        std::process::exit(if res.ok { 0 } else { 1 });
    }

    // Headless mode: run macro pipeline without opening any window.
    if args.iter().any(|a| a.eq_ignore_ascii_case("--silent")) {
        let cfg = queue_display_macro::config::load_config();
        let res = queue_display_macro::execute_macro_pipeline(&cfg);
        std::process::exit(if res.ok { 0 } else { 1 });
    }

    let runner_mode = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--run") || a.eq_ignore_ascii_case("--apply"));

    queue_display_macro::run(runner_mode);
}

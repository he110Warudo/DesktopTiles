#![windows_subsystem = "windows"]
mod app;
mod config;
mod desktop;
mod filesystem;
mod icons;
mod interaction;
mod model;
mod platform;
mod renderer;
mod shell;
mod widget;
fn log(s: &str) {
    use std::io::Write;
    if let Some(path) = std::env::var_os("DESKTOPTILES_LOG")
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(f, "{s}");
    }
}
mod ui;

fn main() {
    if let Err(e) = app::run() {
        log(&e.to_string());
        platform::alert(None, &e.to_string());
    }
}

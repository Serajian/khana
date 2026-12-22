//! Khana shows and reviews the code that agents write.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("Khana runs on macOS and Linux.");

mod core;
mod icons;
mod keymap;
mod theme;
mod ui;

use std::path::PathBuf;

fn main() {
    let mut paths = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.to_str() {
            Some("--version" | "-V") => return println!("khana {}", env!("CARGO_PKG_VERSION")),
            Some("--help" | "-h") => return println!("Usage: khana [project folder]…"),
            _ => paths.push(PathBuf::from(argument)),
        }
    }
    gpui_platform::application().with_assets(icons::Assets).run(|cx| ui::launch(paths, cx));
}

//! Khana shows and reviews the code that agents write.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("Khana runs on macOS and Linux.");

mod core;
mod icons;
mod keymap;
mod theme;
mod ui;

use std::path::PathBuf;

/// Writes what goes wrong in gpui and its graphics to the terminal Khana was started from.
struct Complaints;

impl log::Log for Complaints {
    fn enabled(&self, about: &log::Metadata) -> bool {
        about.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

/// Without a graphics card gpui prefers a software Vulkan, and that of Ubuntu 22.04 leaves the window
/// black. This hides it, so that gpui takes OpenGL. A driver that the user has chosen stays.
// shortcut: programs in Khana's terminal do not find a software Vulkan either, until gpui lets us choose.
#[cfg(target_os = "linux")]
fn avoid_software_vulkan() {
    let card = std::fs::read_dir("/dev/dri").is_ok_and(|mut files| {
        files.any(|file| file.is_ok_and(|it| it.file_name().as_encoded_bytes().starts_with(b"renderD")))
    });
    let chosen = ["VK_ICD_FILENAMES", "VK_DRIVER_FILES"].iter().any(|name| std::env::var_os(name).is_some());
    if !card && !chosen {
        // SAFETY: main calls this before it starts any thread.
        unsafe { std::env::set_var("VK_ICD_FILENAMES", "/none") };
    }
}

fn main() {
    let mut paths = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.to_str() {
            Some("--version" | "-V") => return println!("khana {}", core::update::VERSION),
            Some("--help" | "-h") => return println!("Usage: khana [project folder]…"),
            _ => paths.push(PathBuf::from(argument)),
        }
    }
    // `KHANA_LOG=debug` tells more, for a bug report.
    let level = std::env::var("KHANA_LOG").ok().and_then(|level| level.parse().ok());
    if log::set_logger(&Complaints).is_ok() {
        log::set_max_level(level.unwrap_or(log::LevelFilter::Error));
    }
    #[cfg(target_os = "linux")]
    avoid_software_vulkan();
    let first = match core::instance::first(&core::store::folder(), &paths) {
        Ok(None) => return,
        Ok(first) => first,
        // Better two of them than none.
        Err(error) => {
            eprintln!("khana: {error:#}");
            None
        }
    };
    gpui_platform::application().with_assets(icons::Assets).run(|cx| ui::launch(paths, first, cx));
}

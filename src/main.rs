mod core;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("Khana runs on macOS and Linux only.");

fn main() {}

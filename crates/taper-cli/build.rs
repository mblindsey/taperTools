//! Give `taper` an 8 MB main-thread stack on Windows, like Linux and macOS.
//!
//! Windows gives a program's main thread 1 MB. `run` dispatches every
//! subcommand from one function, and in debug builds its stack frame holds
//! the locals of every branch at once, which outgrew 1 MB.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "windows" {
        if env == "msvc" {
            println!("cargo:rustc-link-arg-bins=/STACK:8388608");
        } else if env == "gnu" {
            println!("cargo:rustc-link-arg-bins=-Wl,--stack,8388608");
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}

//! Builds libburn (vendor/libburn, unaltered upstream 1.5.6) and
//! src/shim.c into a static library, on Linux only: elsewhere TaperTools
//! burns through the system's own CD writer and this crate is empty.

use std::env;
use std::path::{Path, PathBuf};

const SOURCES: &[&str] = &[
    "async",
    "cdtext",
    "cleanup",
    "crc",
    "debug",
    "drive",
    "ecma130ab",
    "file",
    "init",
    "libdax_audioxtr",
    "libdax_msgs",
    "mmc",
    "null",
    "options",
    "read",
    "sbc",
    "sector",
    "sg",
    "source",
    "spc",
    "structure",
    "toc",
    "util",
    "write",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/shim.c");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let vendor = Path::new("vendor/libburn");
    let mut b = cc::Build::new();
    b.warnings(false)
        .include(vendor)
        .define("_GNU_SOURCE", None)
        .define("_FILE_OFFSET_BITS", "64")
        .define("_LARGEFILE_SOURCE", None)
        .define("Libburn_os_has_statvfS", None);
    for s in SOURCES {
        b.file(vendor.join(format!("{s}.c")));
    }
    b.file("src/shim.c");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
        // musl-gcc doesn't see the kernel's headers (linux/cdrom.h,
        // scsi/sg.h ...), which libburn's SCSI layer needs. Offer the
        // system's copies after musl's own, so musl's libc headers win.
        if let Some(dir) = kernel_headers() {
            b.flag(format!("-idirafter{}", dir.display()));
        }
    }
    b.compile("burn");
    println!("cargo:rustc-link-lib=pthread");
}

/// A folder with only the kernel's own headers from /usr/include (linux,
/// asm, asm-generic, scsi), for a musl build.
fn kernel_headers() -> Option<PathBuf> {
    let out = PathBuf::from(env::var_os("OUT_DIR")?).join("kernel-headers");
    let arch = env::var("CARGO_CFG_TARGET_ARCH").ok()?;
    let multiarch = format!("/usr/include/{arch}-linux-gnu");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).ok()?;
    for (from, name) in [
        (PathBuf::from("/usr/include/linux"), "linux"),
        (PathBuf::from("/usr/include/asm-generic"), "asm-generic"),
        (PathBuf::from("/usr/include/scsi"), "scsi"),
        (Path::new(&multiarch).join("asm"), "asm"),
    ] {
        if from.is_dir() {
            copy_dir(&from, &out.join(name)).ok()?;
        }
    }
    Some(out)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()))?;
        } else {
            std::fs::copy(&p, to.join(e.file_name()))?;
        }
    }
    Ok(())
}

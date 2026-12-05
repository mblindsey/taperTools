//! Builds the vendored C codec libraries (WavPack) with the `cc` crate, so no
//! CMake or system libraries are needed and the MSVC runtime setting follows Rust's.

fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    let msvc = target.contains("msvc");

    let mut wv = cc::Build::new();
    wv.include("vendor/wavpack/include").include("vendor/wavpack/src").define("ENABLE_DSD", None).warnings(false);
    if msvc {
        wv.define("_CRT_SECURE_NO_WARNINGS", None);
    } else {
        wv.define("HAVE___BUILTIN_CLZ", None).define("HAVE_FSEEKO", None);
    }
    for f in [
        "common_utils",
        "decorr_utils",
        "entropy_utils",
        "extra1",
        "extra2",
        "open_filename",
        "open_legacy",
        "open_raw",
        "open_utils",
        "pack",
        "pack_dns",
        "pack_floats",
        "pack_utils",
        "read_words",
        "tags",
        "tag_utils",
        "unpack",
        "unpack_floats",
        "unpack_seek",
        "unpack_utils",
        "write_words",
        "pack_dsd",
        "unpack_dsd",
    ] {
        wv.file(format!("vendor/wavpack/src/{f}.c"));
    }
    wv.compile("wavpack");
    println!("cargo:rerun-if-changed=vendor/wavpack");
    println!("cargo:rerun-if-changed=build.rs");
}

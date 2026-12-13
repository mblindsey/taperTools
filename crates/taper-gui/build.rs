//! Gives the Windows .exe its icon (the DAT cassette in
//! `assets/icon/taperbench.ico`), shown by Explorer, the taskbar and
//! shortcuts. Other platforms take their icons elsewhere: the macOS app
//! bundle's TaperBench.icns (CI builds the bundle), and on Linux
//! `assets/taperbench.desktop`; every platform's window gets one at run time.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/taperbench.rc");
    println!("cargo:rerun-if-changed=assets/icon/taperbench.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/taperbench.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("couldn't add the icon to the .exe");
    }
}

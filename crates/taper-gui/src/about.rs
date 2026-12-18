//! The About window: which version and build this is, where the source code
//! lives, the copyright and license notices the GPL asks an interactive
//! program to show, the people the project thanks, and plain-language
//! privacy and warranty notes.
//!
//! It opens from Help › About TaperBench on every platform. On macOS the
//! app menu's own "About TaperBench" shows the system's About panel instead,
//! which reads the version, build, copyright and Credits.html from the app
//! bundle that CI builds (see `macos-universal-gui` in `.github/workflows/ci.yml`).

use eframe::egui;

use crate::help::HelpExt;

/// The copyright line, shown here, in the macOS About panel and in the guide.
pub const COPYRIGHT: &str = "Copyright © 2026 Michael B Lindsey";
/// The taping crew TaperBench is made with, shown under the copyright here,
/// in the macOS About panel's credits, the README and the guide.
pub const SLOGAN: &str = "TEAM KANSASOURI - ARCHIVING SINCE 1997";
const LICENSE: &str = include_str!("../../../LICENSE");
const NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");
/// The people the project thanks. `ACKNOWLEDGEMENTS.md` is the one list:
/// this window reads it, the guide includes it, and a test checks that the
/// README and the macOS About panel say the same.
const ACKNOWLEDGEMENTS_MD: &str = include_str!("../../../ACKNOWLEDGEMENTS.md");
const REPO: &str = env!("CARGO_PKG_REPOSITORY");

/// The app icon, a DAT cassette (made by `ci/icons/make_icons.py`).
const ICON_128: &[u8] = include_bytes!("../assets/icon/taperbench-128.png");
/// The window and taskbar icon. On macOS eframe also puts it in the Dock,
/// so there it's the rounded-square tile that the app bundle uses.
const WINDOW_ICON: &[u8] = if cfg!(target_os = "macos") {
    include_bytes!("../assets/icon/taperbench-macos.png")
} else {
    include_bytes!("../assets/icon/taperbench-256.png")
};

/// The icon for the app's windows.
pub fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(WINDOW_ICON).unwrap_or_default()
}

/// The icon as a texture, for the About window. Loaded once.
fn icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("about-icon-texture");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let img = image::load_from_memory(ICON_128).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let t = ctx.load_texture("about-icon", color, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    Some(t)
}

/// Which version and build of TaperBench this is.
#[derive(Clone, Debug)]
pub struct BuildInfo {
    pub version: &'static str,
    /// The commit it was built from: set when GitHub Actions built it.
    pub commit: Option<&'static str>,
    /// The branch or tag GitHub Actions built (`v0.1.9`, `main`, `64/merge`).
    pub git_ref: Option<&'static str>,
    pub os: &'static str,
    pub arch: &'static str,
    pub debug: bool,
}

impl BuildInfo {
    /// This program's own build.
    pub fn current() -> BuildInfo {
        BuildInfo {
            version: env!("CARGO_PKG_VERSION"),
            commit: option_env!("GITHUB_SHA").filter(|s| !s.is_empty()),
            git_ref: option_env!("GITHUB_REF_NAME").filter(|s| !s.is_empty()),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            debug: cfg!(debug_assertions),
        }
    }

    /// The commit, shortened the way GitHub shows it.
    pub fn short_commit(&self) -> Option<&'static str> {
        self.commit.map(|c| &c[..c.len().min(7)])
    }

    /// "macOS, Apple Silicon", "Windows, x86-64"...
    pub fn platform(&self) -> String {
        let os = match self.os {
            "macos" => "macOS",
            "windows" => "Windows",
            "linux" => "Linux",
            o => o,
        };
        let arch = match (self.os, self.arch) {
            ("macos", "aarch64") => "Apple Silicon",
            ("macos", "x86_64") => "Intel",
            (_, "x86_64") => "x86-64",
            (_, "aarch64") => "ARM64",
            (_, a) => a,
        };
        format!("{os}, {arch}")
    }

    /// The build line under the version: "Build 1e09173 · macOS, Apple Silicon".
    pub fn build_line(&self) -> String {
        let build = match self.short_commit() {
            Some(c) => format!("Build {c}"),
            None => "Built from source".to_string(),
        };
        let debug = if self.debug { " · debug build" } else { "" };
        format!("{build} · {}{debug}", self.platform())
    }

    /// Everything above on one line, to paste into a bug report.
    pub fn summary(&self) -> String {
        format!("TaperBench {} ({})", self.version, self.build_line())
    }

    /// The tag or commit to link the source at: the release's tag, the
    /// commit it was built from, or `main` for a build made elsewhere.
    pub fn source_ref(&self) -> String {
        match (self.git_ref, self.commit) {
            (Some(r), _) if r.starts_with('v') && r[1..] == *self.version => r.to_string(),
            (_, Some(c)) => c.to_string(),
            _ => "main".to_string(),
        }
    }

    /// A file of the source code, at this build's version.
    pub fn source_url(&self, path: &str) -> String {
        format!("{REPO}/blob/{}/{path}", self.source_ref())
    }

    /// This version's release notes: its release page for a release build.
    pub fn release_notes_url(&self) -> String {
        match self.git_ref {
            Some(r) if r.starts_with('v') && r[1..] == *self.version => format!("{REPO}/releases/tag/{r}"),
            _ => self.source_url("CHANGELOG.md"),
        }
    }
}

/// Which notice text the window is showing, if any.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Showing {
    #[default]
    Nothing,
    License,
    Notices,
}

pub struct AboutState {
    pub open: bool,
    pub build: BuildInfo,
    pub showing: Showing,
}

impl Default for AboutState {
    fn default() -> Self {
        AboutState { open: false, build: BuildInfo::current(), showing: Showing::Nothing }
    }
}

/// Plain-language privacy note. It describes what the code does: keep it
/// true when anything that goes online, or stores keys, changes.
pub const PRIVACY: &str = "TaperBench collects nothing about you. It has no account, no \
analytics, no ads and no tracking, and it doesn't check for updates on its own.\n\n\
It goes online only when you ask it to: to check for a newer TaperBench on GitHub, if you \
turn on Check for updates automatically in Settings (once a day at most) or press Check now; \
to look up a setlist (setlist.fm, phish.net and \
other fan sites), to look up a band's abbreviation (the etree wiki and archive.org), to \
find a band on archive.org and other recordings of the same show there (when you open \
Upload's archive.org section or click Find the band), to upload a show there, or to open a \
link like the ones above in your web browser. Each request carries only what that lookup or \
upload needs, and that site's own privacy policy covers it.\n\n\
Your settings, taper profiles and projects stay on this computer. archive.org keys are kept \
in the system's keychain; setlist site API keys are kept with your taper profiles. Plugins \
you load are other people's programs, with their own rules.";

/// Plain-language warranty and sharing note. Not an agreement: the GPL is
/// TaperBench's only license.
pub const NO_WARRANTY: &str = "There's no separate user agreement to accept. The GNU GPL is \
TaperBench's only license, and you don't need to accept it to run the program, only to share \
or change it.\n\n\
TaperBench comes with no warranty, to the extent the law allows (see sections 15 and 16 of \
the license). Keep your masters, and back them up before you process them.\n\n\
What you share is up to you: follow the band's taping and trading policy, and the rules of \
the sites you upload to, such as archive.org's terms of use and the Live Music Archive's \
rules.";

/// The entries of `ACKNOWLEDGEMENTS.md`'s list, in order: each `- ` line
/// between its `ANCHOR: list` and `ANCHOR_END: list` comments.
pub fn acknowledgements() -> Vec<&'static str> {
    ACKNOWLEDGEMENTS_MD
        .lines()
        .skip_while(|l| !l.contains("ANCHOR: list"))
        .take_while(|l| !l.contains("ANCHOR_END: list"))
        .filter_map(|l| l.trim().strip_prefix("- "))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

/// Draws the About window while it's open.
pub fn window(ctx: &egui::Context, state: &mut AboutState) {
    if !state.open {
        return;
    }
    let mut open = true;
    egui::Window::new("About TaperBench")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(480.0)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 60.0))
        .show(ctx, |ui| contents(ui, state));
    if !open || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        state.open = false;
        state.showing = Showing::Nothing;
    }
}

fn contents(ui: &mut egui::Ui, state: &mut AboutState) {
    let b = &state.build;
    ui.set_width(480.0);
    ui.vertical_centered(|ui| {
        if let Some(t) = icon_texture(ui.ctx()) {
            ui.add(egui::Image::new(&t).fit_to_exact_size(egui::vec2(96.0, 96.0)));
        }
        ui.heading(egui::RichText::new("TaperBench").strong().size(24.0));
        ui.label("Gets concert tapes ready to share.");
        ui.add_space(6.0);
        ui.label(egui::RichText::new(format!("Version {}", b.version)).strong());
        ui.weak(b.build_line());
        if ui.small_button("Copy version info").help("about.copy").clicked() {
            ui.ctx().copy_text(b.summary());
        }
    });
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.hyperlink_to("Source code on GitHub", REPO).help("about.source");
        ui.label("·");
        ui.hyperlink_to("Release notes", b.release_notes_url()).help("about.release_notes");
        ui.label("·");
        ui.hyperlink_to("Report a problem", format!("{REPO}/issues")).help("about.issues");
        ui.label("·");
        ui.hyperlink_to("User guide", crate::help::docs_url()).help("about.guide");
    });
    ui.separator();
    ui.label(COPYRIGHT);
    ui.label(egui::RichText::new(SLOGAN).small().strong());
    ui.label(
        "TaperBench is free software: you can share it and change it under the GNU General Public \
         License, version 3. Its source code is under version 3 or (at your option) any later \
         version; this program is built with parts under the Lesser GPL version 3 only, so it is \
         under version 3 only. It comes with ABSOLUTELY NO WARRANTY.",
    );
    ui.horizontal(|ui| {
        let mut toggle = |ui: &mut egui::Ui, label: &str, key: &str, which: Showing| {
            let on = state.showing == which;
            if ui.selectable_label(on, label).help(key).clicked() {
                state.showing = if on { Showing::Nothing } else { which };
            }
        };
        toggle(ui, "License", "about.license", Showing::License);
        toggle(ui, "Third-party notices", "about.notices", Showing::Notices);
        ui.hyperlink_to("All license texts online", state.build.source_url("THIRD_PARTY_LICENSES.html"))
            .help("about.notices");
    });
    let text = match state.showing {
        Showing::Nothing => None,
        Showing::License => Some(LICENSE),
        Showing::Notices => Some(NOTICES),
    };
    if let Some(text) = text {
        egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.label(egui::RichText::new(text).monospace().size(11.0));
        });
    }
    let thanks = acknowledgements();
    if !thanks.is_empty() {
        ui.separator();
        ui.label(egui::RichText::new("Acknowledgements").strong()).help("about.acknowledgements");
        for name in thanks {
            ui.label(name);
        }
    }
    ui.separator();
    egui::CollapsingHeader::new("Privacy").id_salt("about-privacy").show(ui, |ui| {
        ui.label(PRIVACY);
    });
    egui::CollapsingHeader::new("No warranty, and sharing responsibly").id_salt("about-terms").show(ui, |ui| {
        ui.label(NO_WARRANTY);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> BuildInfo {
        BuildInfo {
            version: "0.1.9",
            commit: Some("1e091731234567890abcdef1234567890abcdef0"),
            git_ref: Some("v0.1.9"),
            os: "macos",
            arch: "aarch64",
            debug: false,
        }
    }

    #[test]
    fn release_build_links_its_tag() {
        let b = release();
        assert_eq!(b.build_line(), "Build 1e09173 · macOS, Apple Silicon");
        assert_eq!(b.summary(), "TaperBench 0.1.9 (Build 1e09173 · macOS, Apple Silicon)");
        assert_eq!(b.source_url("LICENSE"), "https://github.com/mblindsey/taperbench/blob/v0.1.9/LICENSE");
        assert_eq!(b.release_notes_url(), "https://github.com/mblindsey/taperbench/releases/tag/v0.1.9");
    }

    #[test]
    fn main_build_links_its_commit() {
        let b = BuildInfo { git_ref: Some("main"), os: "windows", arch: "x86_64", ..release() };
        assert_eq!(b.build_line(), "Build 1e09173 · Windows, x86-64");
        assert_eq!(
            b.release_notes_url(),
            "https://github.com/mblindsey/taperbench/blob/1e091731234567890abcdef1234567890abcdef0/CHANGELOG.md"
        );
    }

    #[test]
    fn local_build_links_main() {
        let b = BuildInfo { commit: None, git_ref: None, os: "linux", arch: "aarch64", debug: true, ..release() };
        assert_eq!(b.build_line(), "Built from source · Linux, ARM64 · debug build");
        assert_eq!(b.source_url("LICENSE"), "https://github.com/mblindsey/taperbench/blob/main/LICENSE");
    }

    #[test]
    fn current_build_is_this_version() {
        assert_eq!(BuildInfo::current().version, env!("CARGO_PKG_VERSION"));
        assert!(LICENSE.contains("GNU GENERAL PUBLIC LICENSE"));
        assert!(NOTICES.starts_with("# Third-party notices"));
    }

    #[test]
    fn icons_decode() {
        let i = window_icon();
        assert!(i.width >= 256 && i.height == i.width, "{}x{}", i.width, i.height);
        assert_eq!(image::load_from_memory(ICON_128).unwrap().width(), 128);
    }

    /// The macOS About panel and the guide carry the same copyright line and
    /// slogan.
    #[test]
    fn copyright_matches_the_mac_bundle_and_guide() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for f in [".github/workflows/ci.yml", "docs/src/licenses.md", "README.md"] {
            let text = std::fs::read_to_string(root.join(f)).unwrap().replace('\n', " ");
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(text.contains(COPYRIGHT), "{f} doesn't say {COPYRIGHT:?}");
        }
        for f in ["ci/macos/Credits.html", "docs/src/licenses.md", "README.md"] {
            let text = std::fs::read_to_string(root.join(f)).unwrap();
            assert!(text.contains(SLOGAN), "{f} doesn't say {SLOGAN:?}");
        }
    }

    /// macOS reads an HTML file with no charset as Windows-1252, which turns
    /// "·" into "Â·" and "›" into "â€º" in the About panel. Every HTML file
    /// the app bundle carries must say it's UTF-8.
    #[test]
    fn bundled_html_declares_utf8() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for f in ["ci/macos/Credits.html", "THIRD_PARTY_LICENSES.html", "ci/about.hbs"] {
            let text = std::fs::read_to_string(root.join(f)).unwrap().to_ascii_lowercase();
            let head = &text[..text.find("<body").unwrap_or(text.len())];
            assert!(
                head.contains("charset=utf-8") || head.contains("charset=\"utf-8\""),
                "{f} doesn't declare charset=utf-8 before <body>"
            );
        }
    }

    /// `ACKNOWLEDGEMENTS.md` is the one list. The README and the macOS About
    /// panel can't read it, so they carry copies: each must name everyone.
    #[test]
    fn acknowledgements_match_the_readme_and_mac_bundle() {
        let thanks = acknowledgements();
        assert!(thanks.contains(&"Brian Price brian@liverecording.org (aka phanophish)"), "{thanks:?}");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for f in ["README.md", "ci/macos/Credits.html"] {
            let text = std::fs::read_to_string(root.join(f)).unwrap();
            for name in &thanks {
                assert!(text.contains(name), "{f} doesn't thank {name:?}: copy it from ACKNOWLEDGEMENTS.md");
            }
        }
        let guide = std::fs::read_to_string(root.join("docs/src/licenses.md")).unwrap();
        assert!(guide.contains("{{#include ../../ACKNOWLEDGEMENTS.md:list}}"));
    }
}

//! Tooltips and links to the user guide.
//!
//! All tooltip text lives in `help/tooltips.toml`, next to this crate's
//! `Cargo.toml`, so it can be edited without touching the code. Each entry
//! names a page and anchor of the user guide (the mdBook in `docs/`), which is
//! published at [`docs_url`].
//!
//! The ways to get help follow common desktop conventions:
//! - hover any control for a tooltip, with a "Learn more" link to the guide;
//! - press F1 (Windows, Linux) or Cmd+? (macOS) to open the guide at the
//!   control under the pointer, or at the current tab's page;
//! - the "?" buttons next to headings and the Help button in the tab bar.

use std::collections::HashMap;
use std::sync::OnceLock;

use eframe::egui;

const TOOLTIPS: &str = include_str!("../help/tooltips.toml");

/// One tooltip: short text, and the guide page it links to.
#[derive(Debug, Clone)]
pub struct Entry {
    pub tip: String,
    /// Page and anchor in the guide's sources, e.g. `convert.md#flac-level`.
    pub doc: String,
}

pub struct Help {
    pub docs_url: String,
    pub entries: HashMap<String, Entry>,
}

/// Parse the tooltip file. Nested tables give dotted keys: `[convert.format]`
/// is the entry `convert.format`.
pub fn parse(text: &str) -> Result<Help, String> {
    let table: toml::Table = text.parse().map_err(|e| format!("tooltips.toml: {e}"))?;
    let docs_url = table
        .get("docs_url")
        .and_then(|v| v.as_str())
        .ok_or("tooltips.toml: missing docs_url")?
        .trim_end_matches('/')
        .to_string();
    let mut entries = HashMap::new();
    fn walk(prefix: &str, t: &toml::Table, out: &mut HashMap<String, Entry>) -> Result<(), String> {
        for (k, v) in t {
            let Some(sub) = v.as_table() else { continue };
            let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
            if let Some(tip) = sub.get("tip") {
                let tip = tip.as_str().ok_or(format!("{key}: tip must be text"))?;
                let doc = sub.get("doc").and_then(|d| d.as_str()).ok_or(format!("{key}: missing doc"))?;
                out.insert(key.clone(), Entry { tip: tidy(tip), doc: doc.to_string() });
            }
            walk(&key, sub, out)?;
        }
        Ok(())
    }
    walk("", &table, &mut entries)?;
    Ok(Help { docs_url, entries })
}

/// Join wrapped lines into paragraphs: single line breaks become spaces,
/// blank lines stay as paragraph breaks.
fn tidy(s: &str) -> String {
    s.trim().split("\n\n").map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n\n")
}

fn help() -> &'static Help {
    static HELP: OnceLock<Help> = OnceLock::new();
    HELP.get_or_init(|| {
        parse(TOOLTIPS).unwrap_or_else(|e| {
            eprintln!("{e}");
            Help { docs_url: String::new(), entries: HashMap::new() }
        })
    })
}

/// Address of the online user guide.
pub fn docs_url() -> &'static str {
    &help().docs_url
}

/// Web address of a guide page: `convert.md#flac-level` becomes
/// `https://taperbench.com/convert.html#flac-level`.
pub fn page_url(doc: &str) -> String {
    let (page, anchor) = doc.split_once('#').map_or((doc, None), |(p, a)| (p, Some(a)));
    let page = page.strip_suffix(".md").map_or(page.to_string(), |p| format!("{p}.html"));
    // docs_url ends in "/"; trim it so the address has no "//".
    let base = docs_url().trim_end_matches('/');
    match anchor {
        Some(a) => format!("{base}/{page}#{a}"),
        None => format!("{base}/{page}"),
    }
}

/// Open a guide page (`page.md#anchor`) in the web browser.
pub fn open_doc(ctx: &egui::Context, doc: &str) {
    ctx.open_url(egui::OpenUrl::new_tab(page_url(doc)));
}

/// Open the guide at the entry for `key`.
pub fn open(ctx: &egui::Context, key: &str) {
    if let Some(e) = help().entries.get(key) {
        open_doc(ctx, &e.doc);
    }
}

fn hovered_id() -> egui::Id {
    egui::Id::unique("help-hovered")
}

fn tooltip_ui(ui: &mut egui::Ui, e: &Entry) {
    ui.set_max_width(ui.spacing().tooltip_width.max(320.0));
    ui.label(&e.tip);
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        if ui.link("Learn more").clicked() {
            open_doc(ui.ctx(), &e.doc);
        }
        ui.weak(if cfg!(target_os = "macos") { "or press Cmd+?" } else { "or press F1" });
    });
}

/// Adds the tooltip for `key` to a widget.
pub trait HelpExt {
    fn help(self, key: &str) -> Self;
}

impl HelpExt for egui::Response {
    fn help(self, key: &str) -> Self {
        // A missing key shows no tooltip; the tests catch typos.
        let Some(e) = help().entries.get(key) else { return self };
        if self.contains_pointer() {
            self.ctx.data_mut(|d| d.insert_temp(hovered_id(), key.to_string()));
        }
        self.on_hover_ui(|ui| tooltip_ui(ui, e)).on_disabled_hover_ui(|ui| tooltip_ui(ui, e))
    }
}

/// A small "?" button that opens the guide at `key`.
pub fn button(ui: &mut egui::Ui, key: &str) -> egui::Response {
    // At least 24 by 24 px, like every other control (WCAG 2.5.8).
    let t = crate::typography::TARGET;
    let r = ui.add(egui::Button::new("?").min_size(egui::vec2(t, t))).help(key);
    if r.clicked() {
        open(ui.ctx(), key);
    }
    r
}

/// A tab's heading with a "?" button beside it.
pub fn heading(ui: &mut egui::Ui, text: &str, key: &str) {
    ui.horizontal(|ui| {
        ui.heading(text).help(key);
        button(ui, key);
    });
}

/// A section title (15 px bold) with a "?" button beside it.
pub fn section(ui: &mut egui::Ui, text: &str, key: &str) {
    ui.horizontal(|ui| {
        ui.label(crate::typography::section(text)).help(key);
        button(ui, key);
    });
}

/// Keeps tooltips (and hover highlights) to the window people are using.
/// When another app is in front, the window system still reports the mouse
/// moving over the parts of this window it can see, and egui would pop
/// tooltips up behind the other app. While the window is in the background
/// the pointer is hidden from egui, except for a scroll wheel turned over
/// it, which still scrolls the pane under the mouse as on any desktop.
#[derive(Default)]
pub struct BackgroundPointer {
    /// Where the mouse last was over the window.
    last: Option<egui::Pos2>,
    /// The pointer is already hidden from egui.
    hidden: bool,
}

impl BackgroundPointer {
    /// Call from `raw_input_hook`, before egui sees the frame's input.
    pub fn filter(&mut self, raw: &mut egui::RawInput) {
        for e in &raw.events {
            match e {
                egui::Event::PointerMoved(p) => self.last = Some(*p),
                egui::Event::PointerGone => self.last = None,
                _ => {}
            }
        }
        if raw.focused {
            if self.hidden {
                // Put the pointer back where it is, so hover works at once.
                if let Some(p) = self.last {
                    raw.events.insert(0, egui::Event::PointerMoved(p));
                }
                self.hidden = false;
            }
            return;
        }
        raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_)));
        let scrolling = raw.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }));
        match self.last {
            // egui blocks tooltips for a moment after a scroll, and the
            // pointer is hidden again the frame after.
            Some(p) if scrolling => {
                raw.events.insert(0, egui::Event::PointerMoved(p));
                self.hidden = false;
            }
            _ if !self.hidden => {
                raw.events.push(egui::Event::PointerGone);
                self.hidden = true;
            }
            _ => {}
        }
    }
}

/// Point F1 (Cmd+? on macOS) at the entry for `key` while the pointer is
/// over an area that shouldn't show a tooltip, such as the waveform, where
/// one would follow the pointer around.
pub fn mark_hovered(ctx: &egui::Context, key: &str) {
    ctx.data_mut(|d| d.insert_temp(hovered_id(), key.to_string()));
}

/// Call once at the start of each frame.
pub fn begin_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<String>(hovered_id()));
}

/// Call once at the end of each frame: F1 (or Cmd+? on macOS) opens the
/// guide at the hovered control, or at `fallback` (the current tab's entry).
pub fn end_frame(ctx: &egui::Context, fallback: &str) {
    let pressed = ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, egui::Key::F1)
            || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Questionmark)
            || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Slash)
            || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Questionmark)
    });
    if pressed {
        let key = ctx.data(|d| d.get_temp::<String>(hovered_id())).unwrap_or_else(|| fallback.to_string());
        open(ctx, &key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
    }

    fn raw(focused: bool, events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput { focused, events, ..Default::default() }
    }

    #[test]
    fn background_window_shows_no_tooltips() {
        let at = egui::pos2(10.0, 20.0);
        let moved = egui::Event::PointerMoved(at);
        let mut bg = BackgroundPointer::default();
        // In front: the pointer goes through untouched.
        let mut r = raw(true, vec![moved.clone()]);
        bg.filter(&mut r);
        assert_eq!(r.events, [moved]);
        // Behind another app: moves are dropped and the pointer is gone, once.
        let mut r = raw(false, vec![egui::Event::PointerMoved(egui::pos2(30.0, 40.0))]);
        bg.filter(&mut r);
        assert_eq!(r.events, [egui::Event::PointerGone]);
        let mut r = raw(false, vec![]);
        bg.filter(&mut r);
        assert!(r.events.is_empty());
        // A scroll wheel still scrolls the pane under the mouse.
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, -1.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        let mut r = raw(false, vec![wheel.clone()]);
        bg.filter(&mut r);
        assert_eq!(r.events, [egui::Event::PointerMoved(egui::pos2(30.0, 40.0)), wheel]);
        let mut r = raw(false, vec![]);
        bg.filter(&mut r);
        assert_eq!(r.events, [egui::Event::PointerGone]);
        // Back in front: the pointer is put back where it is.
        let mut r = raw(true, vec![egui::Event::WindowFocused(true)]);
        bg.filter(&mut r);
        assert_eq!(r.events, [egui::Event::PointerMoved(egui::pos2(30.0, 40.0)), egui::Event::WindowFocused(true)]);
    }

    #[test]
    fn tooltips_parse() {
        let h = parse(TOOLTIPS).unwrap();
        assert!(h.docs_url.starts_with("https://"));
        assert!(h.entries.len() > 50);
        assert!(h.entries.contains_key("convert.format"));
    }

    #[test]
    fn urls() {
        let u = page_url("convert.md#flac-level");
        assert!(u.ends_with("/convert.html#flac-level"), "{u}");
        assert!(page_url("index.md").ends_with("/index.html"));
    }

    #[test]
    fn tidy_keeps_paragraphs() {
        assert_eq!(tidy("  a\n  b\n\n c  "), "a b\n\nc");
    }

    /// Every tooltip links to a page that exists, at an anchor that exists
    /// (written `{#anchor}` after a heading).
    #[test]
    fn every_link_points_into_the_guide() {
        let docs = root().join("../../docs/src");
        let h = parse(TOOLTIPS).unwrap();
        let mut bad = Vec::new();
        for (key, e) in &h.entries {
            let (page, anchor) = e.doc.split_once('#').map_or((e.doc.as_str(), None), |(p, a)| (p, Some(a)));
            let Ok(text) = std::fs::read_to_string(docs.join(page)) else {
                bad.push(format!("{key}: no page docs/src/{page}"));
                continue;
            };
            if let Some(a) = anchor {
                if !text.contains(&format!("{{#{a}}}")) {
                    bad.push(format!("{key}: no {{#{a}}} in docs/src/{page}"));
                }
            }
        }
        bad.sort();
        assert!(bad.is_empty(), "broken help links:\n{}", bad.join("\n"));
    }

    /// Every key the code asks for has an entry in tooltips.toml.
    #[test]
    fn every_key_used_has_a_tooltip() {
        let h = parse(TOOLTIPS).unwrap();
        let mut sources = Vec::new();
        fn collect(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    collect(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        collect(&root().join("src"), &mut sources);
        let mut missing = Vec::new();
        let mut used = 0;
        for f in sources {
            let text = std::fs::read_to_string(&f).unwrap();
            // Keys are the first string literal after one of these calls.
            for pat in [".help(\"", "help::button(ui, \"", "help::open(ctx, \"", "help::mark_hovered(ctx, \""] {
                for (i, _) in text.match_indices(pat) {
                    let rest = &text[i + pat.len()..];
                    let key = &rest[..rest.find('"').unwrap()];
                    used += 1;
                    if !h.entries.contains_key(key) {
                        missing.push(format!("{}: {key}", f.file_name().unwrap().to_string_lossy()));
                    }
                }
            }
            // heading/section pass the key as the second string.
            for pat in ["help::heading(ui, \"", "help::section(ui, \""] {
                for (i, _) in text.match_indices(pat) {
                    let rest = &text[i + pat.len()..];
                    let rest = &rest[rest.find('"').unwrap() + 1..];
                    let rest = &rest[rest.find('"').unwrap() + 1..];
                    let key = &rest[..rest.find('"').unwrap()];
                    used += 1;
                    if !h.entries.contains_key(key) {
                        missing.push(format!("{}: {key}", f.file_name().unwrap().to_string_lossy()));
                    }
                }
            }
        }
        assert!(used > 50, "only found {used} help keys in the code");
        missing.sort();
        assert!(missing.is_empty(), "keys with no tooltip:\n{}", missing.join("\n"));
    }
}

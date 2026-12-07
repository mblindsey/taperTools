//! Resizable panes, the same everywhere: one helper shows every side and
//! bottom panel (the Editor's Processing, Mixer and Split list, the Files
//! tab's Recording section and the log), so they all behave alike:
//!
//! - The divider follows the pointer, shows a resize cursor and a highlight
//!   when hovered, and double-clicking it puts the pane back to its default
//!   size.
//! - Dragging a pane below its smallest size closes it; dragging the edge
//!   it closed to (or its toggle button) opens it again. Opening and
//!   closing slide.
//! - A pane is the size you made it: what's inside can't push it wider or
//!   taller (rows wrap, lists scroll, anything else is clipped at its edge).
//! - A pane never takes the room the rest of the window needs (`keep`), so
//!   the waveform and the other panes stay usable in a small window.
//! - Sizes, which panes are open and the window's size are kept in
//!   `layout.toml` in the settings folder, and "Reset layout" puts them all
//!   back as they were when TaperTools was installed.
//!
//! egui keeps a panel's size in its own memory, where content that doesn't
//! wrap makes it grow; here the size is ours, handed to egui each frame
//! (except while it's being dragged).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use eframe::egui::{self, IdSalt, Rect, Ui, UiBuilder, Vec2};
use serde::{Deserialize, Serialize};

/// Which edge of its area a pane is fixed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Bottom,
}

impl Side {
    /// 0 (x) for side panes, 1 (y) for the bottom one.
    fn axis(self) -> usize {
        match self {
            Side::Left | Side::Right => 0,
            Side::Bottom => 1,
        }
    }
}

/// A pane's fixed details.
#[derive(Clone, Copy, Debug)]
pub struct Pane {
    /// Unique among panes; also its key in `layout.toml`.
    pub name: &'static str,
    pub side: Side,
    /// Its size until the user changes it (points).
    pub default: f32,
    /// The smallest it can be dragged to; dragging further closes it.
    pub min: f32,
    /// The largest it can be.
    pub max: f32,
    /// Room it always leaves for the rest of its area (points).
    pub keep: f32,
    /// Its own background, in place of the usual panel look.
    pub fill: Option<egui::Color32>,
}

/// The Editor's Processing pane (left).
pub const PROCESSING: Pane = Pane {
    name: "editor-processing",
    side: Side::Left,
    default: 380.0,
    min: 260.0,
    max: 720.0,
    keep: 600.0,
    fill: None,
};
/// The Editor's mixer dock (bottom).
pub const MIXER: Pane = Pane {
    name: "editor-mixer",
    side: Side::Bottom,
    default: 250.0,
    min: 150.0,
    max: 520.0,
    keep: 170.0,
    fill: Some(egui::Color32::from_gray(24)),
};
/// The Editor's split list (right).
pub const SPLITS: Pane =
    Pane { name: "editor-splits", side: Side::Right, default: 540.0, min: 240.0, max: 800.0, keep: 400.0, fill: None };
/// The log and status bar at the bottom of the window.
pub const LOG: Pane =
    Pane { name: "log", side: Side::Bottom, default: 130.0, min: 48.0, max: 600.0, keep: 360.0, fill: None };
/// The Files tab's Recording section (bottom).
pub const FILES_RECORDING: Pane = Pane {
    name: "files-recording",
    side: Side::Bottom,
    default: 240.0,
    min: 80.0,
    max: 700.0,
    keep: 160.0,
    fill: None,
};

/// What "Reset layout" does, for its tooltip.
const RESET_TIP: &str = "Every pane back to its starting size and open, and the window back to its starting size.";

/// The window's size when there's none saved (points).
pub const WINDOW_DEFAULT: [f32; 2] = [1360.0, 900.0];

/// Pane sizes, which are closed and the window's size, as kept in `layout.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Sizes the user dragged panes to, by name; the rest are at their default.
    pub sizes: BTreeMap<String, f32>,
    /// Panes the user closed.
    pub closed: BTreeSet<String>,
    /// The window's inner size, in points.
    pub window: Option<[f32; 2]>,
}

/// The layout, and when it last changed.
#[derive(Debug, Default)]
pub struct Layout {
    pub saved: Saved,
    /// Where it's kept; `None` in tests and when there's no settings folder.
    path: Option<PathBuf>,
    /// Changed since it was last written.
    dirty: bool,
    /// The window's size last frame and when it last changed (seconds), so
    /// it's written once the user stops resizing.
    window_seen: Option<(Vec2, f64)>,
}

impl Layout {
    /// Reads `layout.toml` (an empty layout when there's none, or it can't be read).
    pub fn load() -> Layout {
        let path = taper_core::profile::config_dir().ok().map(|d| d.join("layout.toml"));
        let saved = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        Layout { saved, path, dirty: false, window_seen: None }
    }

    /// The window size to open at: the saved one, or the default.
    pub fn window_size(&self) -> [f32; 2] {
        match self.saved.window {
            Some([w, h]) if w.is_finite() && h.is_finite() && w >= 200.0 && h >= 200.0 => [w, h],
            _ => WINDOW_DEFAULT,
        }
    }

    pub fn is_open(&self, pane: &Pane) -> bool {
        !self.saved.closed.contains(pane.name)
    }

    pub fn set_open(&mut self, pane: &Pane, open: bool) {
        let changed =
            if open { self.saved.closed.remove(pane.name) } else { self.saved.closed.insert(pane.name.into()) };
        self.dirty |= changed;
    }

    /// A toggle button that opens and closes `pane`; right-click it for
    /// "Reset layout".
    pub fn toggle(&mut self, ui: &mut Ui, pane: &Pane, label: &str) -> egui::Response {
        let mut open = self.is_open(pane);
        let r = ui.toggle_value(&mut open, label);
        self.set_open(pane, open);
        let mut reset = false;
        r.context_menu(|ui| {
            if ui.button("Reset layout").on_hover_text(RESET_TIP).clicked() {
                reset = true;
                ui.close();
            }
        });
        if reset {
            self.reset(ui.ctx());
        }
        r
    }

    /// The size `pane` is shown at, before fitting it to the window.
    pub fn size(&self, pane: &Pane) -> f32 {
        self.saved.sizes.get(pane.name).copied().filter(|s| s.is_finite()).unwrap_or(pane.default)
    }

    /// Every pane back to its default size and open, and the window back to
    /// its default size.
    pub fn reset(&mut self, ctx: &egui::Context) {
        let window = self.saved.window.is_some();
        self.saved = Saved::default();
        self.dirty = true;
        if window {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(WINDOW_DEFAULT.into()));
        }
    }

    /// Shows `pane` (when open) at the edge of `ui`'s free area, with
    /// `add_contents` inside it. Returns what `add_contents` did, if it ran.
    pub fn show<R>(&mut self, ui: &mut Ui, pane: &Pane, add_contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let axis = pane.side.axis();
        let available = ui.available_rect_before_wrap().size()[axis];
        let (min, max) = fit(pane, available);
        let id = ui.scope_id().with_salt(IdSalt::new(pane.name));
        let handle = ui.read_response(id.with("__resize"));
        let dragging = handle.as_ref().is_some_and(|r| r.dragged() || r.drag_stopped());
        let reset = handle.as_ref().is_some_and(|r| r.double_clicked());
        if reset {
            self.dirty |= self.saved.sizes.remove(pane.name).is_some();
        }
        if !dragging {
            // The size is ours: hand it to egui, so content can't grow it.
            let size = self.size(pane).clamp(min, max);
            let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(size));
            ui.ctx().data_mut(|d| d.insert_persisted(id, egui::PanelState { outer_rect: rect }));
        }
        let panel = match pane.side {
            Side::Left => egui::Panel::left(pane.name),
            Side::Right => egui::Panel::right(pane.name),
            Side::Bottom => egui::Panel::bottom(pane.name),
        }
        .resizable(true)
        .default_size(pane.default)
        .size_range(min..=max);
        let panel = match pane.fill {
            Some(fill) => panel.frame(egui::Frame::new().fill(fill).inner_margin(6.0)),
            None => panel,
        };
        let was_open = self.is_open(pane);
        let mut open = was_open;
        let shown = panel.show_collapsible(ui, &mut open, |ui| contained(ui, add_contents));
        if reset {
            // Double-clicking the divider resets its size; egui would close it.
            open = was_open;
        }
        self.set_open(pane, open);
        if let (Some(h), Some(shown)) = (&handle, &shown) {
            if h.drag_stopped() && open {
                let size = shown.response.rect.size()[axis].clamp(min, max);
                self.saved.sizes.insert(pane.name.into(), size);
                self.dirty = true;
            }
        }
        shown.map(|s| s.inner)
    }

    /// Keeps the window's size, once it has stopped changing for half a
    /// second (not while maximized or full screen).
    pub fn track_window(&mut self, ctx: &egui::Context) {
        let (size, now, whole) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect.map(|r| r.size()), i.time, v.maximized == Some(true) || v.fullscreen == Some(true))
        });
        let Some(size) = size.filter(|_| !whole) else { return };
        match self.window_seen {
            Some((seen, since)) if seen == size => {
                let want = Some([size.x.round(), size.y.round()]);
                if now - since >= 0.5 && self.saved.window != want {
                    self.saved.window = want;
                    self.dirty = true;
                }
            }
            seen => {
                self.window_seen = Some((size, now));
                if seen.is_some() {
                    // Look again once the user has stopped.
                    ctx.request_repaint_after(std::time::Duration::from_millis(600));
                }
            }
        }
    }

    /// Writes `layout.toml` when something changed.
    pub fn save_if_changed(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let Some(path) = &self.path else { return };
        if let Ok(text) = toml::to_string(&self.saved) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, text);
        }
    }
}

/// The smallest and largest `pane` can be with `available` points along its
/// axis: never more than leaves `pane.keep` for the rest, and in a cramped
/// window its smallest size gives way first.
fn fit(pane: &Pane, available: f32) -> (f32, f32) {
    let max = pane.max.min(available - pane.keep).max(0.0);
    let min = pane.min.min(max).min(available * 0.5).max(0.0);
    (min, max.max(min))
}

/// Runs `add_contents` in a child of `ui` that is exactly `ui`'s free area:
/// what doesn't fit is clipped rather than making the pane bigger.
fn contained<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap();
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(*ui.layout()));
    child.shrink_clip_rect(rect);
    let r = add_contents(&mut child);
    ui.advance_cursor_after_rect(rect);
    r
}

/// The [`Id`] egui keeps `pane`'s size under, in `ui` (for tests).
#[cfg(test)]
fn panel_id(ui: &Ui, pane: &Pane) -> egui::Id {
    ui.scope_id().with_salt(IdSalt::new(pane.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, size: Vec2, f: impl FnMut(&mut Ui)) {
        let input =
            egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let mut f = f;
        let mut out = ctx.run_ui(input, |ui| f(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn fit_keeps_room_for_the_rest() {
        assert_eq!(fit(&PROCESSING, 1600.0), (260.0, 720.0));
        assert_eq!(fit(&PROCESSING, 1000.0), (260.0, 400.0));
        // Cramped: the smallest size gives way.
        let (min, max) = fit(&PROCESSING, 700.0);
        assert!(min <= max && max <= 100.0, "{min} {max}");
        assert_eq!(fit(&LOG, 100.0), (0.0, 0.0));
    }

    #[test]
    fn wide_content_does_not_grow_a_pane() {
        let ctx = egui::Context::default();
        let mut layout = Layout::default();
        let mut width = 0.0;
        for _ in 0..4 {
            frame(&ctx, Vec2::new(1600.0, 900.0), |ui| {
                layout.show(ui, &PROCESSING, |ui| {
                    ui.horizontal(|ui| ui.label("a very long line that does not wrap ".repeat(20)));
                });
                let state = egui::PanelState::load(ui.ctx(), panel_id(ui, &PROCESSING));
                width = state.expect("our id is egui's id").size().x;
            });
        }
        assert!((width - PROCESSING.default).abs() < 1.0, "{width}");
    }

    #[test]
    fn closed_panes_and_sizes_round_trip() {
        let mut layout = Layout::default();
        layout.set_open(&MIXER, false);
        layout.saved.sizes.insert(SPLITS.name.into(), 420.0);
        layout.saved.window = Some([1200.0, 800.0]);
        let text = toml::to_string(&layout.saved).unwrap();
        let back: Saved = toml::from_str(&text).unwrap();
        assert_eq!(back, layout.saved);
        assert!(!layout.is_open(&MIXER));
        assert!(layout.is_open(&SPLITS));
        assert_eq!(layout.size(&SPLITS), 420.0);
        layout.reset(&egui::Context::default());
        assert!(layout.is_open(&MIXER));
        assert_eq!(layout.size(&SPLITS), SPLITS.default);
        assert_eq!(layout.window_size(), WINDOW_DEFAULT);
    }
}

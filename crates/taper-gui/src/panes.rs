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
//! Inside a view, a [`Divider`] (one line between two parts, such as the
//! Editor's track headers and waveform, or its overview strip and lanes)
//! and a [`Stack`] (lanes sharing a height, split by lines between them)
//! behave the same way: resize cursor and highlight on hover, drag to
//! resize, double-click to put back, kept in `layout.toml`, put back by
//! "Reset layout".
//!
//! This is the splitter ("sash", "split view", "paned") that macOS, Windows
//! and GNOME all describe the same way, and that the W3C ARIA "window
//! splitter" pattern writes down: a thin line between two parts, a
//! two-headed arrow cursor over it, drag to move it, a smallest and largest
//! size, and the size remembered. TaperTools draws its own window with egui,
//! so it looks and works the same on all three. Anything new that splits
//! a view in two uses a [`Pane`], [`Divider`] or [`Stack`] from here.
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
    // The shortest strip with every part in its place, plus the dock's
    // title row and margins: any shorter and the strips would have to
    // scroll (see mixer::STRIP_MIN_H).
    min: crate::mixer::STRIP_MIN_H + 36.0,
    max: 520.0,
    keep: 170.0,
    fill: Some(egui::Color32::from_gray(24)),
};
/// The Editor's split list (right).
pub const SPLITS: Pane =
    Pane { name: "editor-splits", side: Side::Right, default: 540.0, min: 240.0, max: 800.0, keep: 400.0, fill: None };
/// The log, just above the status bar at the bottom of the window.
pub const LOG: Pane =
    Pane { name: "log", side: Side::Bottom, default: 100.0, min: 48.0, max: 600.0, keep: 360.0, fill: None };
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

/// A line between two parts of one view, dragged to resize the first part.
#[derive(Clone, Copy, Debug)]
pub struct Divider {
    /// Unique among panes and dividers; also its key in `layout.toml`.
    pub name: &'static str,
    /// 0: an upright line dragged sideways (sets a width); 1: a level line
    /// dragged up and down (sets a height).
    pub axis: usize,
    pub default: f32,
    pub min: f32,
    pub max: f32,
    /// Room it always leaves for the part after it (points).
    pub keep: f32,
}

/// The Editor's track headers (the controls left of the waveform): their width.
pub const TRACK_HEADERS: Divider =
    Divider { name: "editor-track-headers", axis: 0, default: 236.0, min: 120.0, max: 520.0, keep: 240.0 };
/// The Editor's overview strip (the whole show, above the lanes): its height.
pub const OVERVIEW: Divider =
    Divider { name: "editor-overview", axis: 1, default: 36.0, min: 18.0, max: 160.0, keep: 100.0 };

/// Lanes stacked one above the other that share a height, with a line
/// between each two that moves the room from one to the other.
#[derive(Clone, Copy, Debug)]
pub struct Stack {
    /// Its key in `layout.toml`.
    pub name: &'static str,
    /// The smallest a lane can be dragged to (points), when there's room.
    pub min: f32,
}

/// The Editor's track lanes (one per channel).
pub const LANES: Stack = Stack { name: "editor-lanes", min: 28.0 };

/// What "Reset layout" does, for its tooltip.
const RESET_TIP: &str = "Every pane, divider and track lane back to its starting size, every pane open, and the window back to its starting size.";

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
    /// How stacked lanes share their height (relative sizes), by name.
    pub shares: BTreeMap<String, Vec<f32>>,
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
            Some(fill) => panel.frame(egui::Frame::new().fill(crate::theme::desk().tint(fill)).inner_margin(6.0)),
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

    /// The size `divider` is at, before fitting it to the room there is.
    pub fn divider_size(&self, divider: &Divider) -> f32 {
        self.saved.sizes.get(divider.name).copied().filter(|s| s.is_finite()).unwrap_or(divider.default)
    }

    /// The size to lay out the part before `divider` at, with `available`
    /// points along its axis for both parts.
    pub fn divider_fit(&self, divider: &Divider, available: f32) -> f32 {
        let (min, max) = fit_divider(divider, available);
        self.divider_size(divider).clamp(min, max)
    }

    /// The handle for `divider`, at `at` along its axis and spanning
    /// `across` (the other axis), for a part that starts at `start` and has
    /// `available` points for it and the part after it. Call it after the
    /// widgets under it, so it's the one the pointer finds. A drag shows in
    /// the next frame's [`Layout::divider_fit`].
    pub fn divider(
        &mut self,
        ui: &Ui,
        divider: &Divider,
        start: f32,
        at: f32,
        across: egui::Rangef,
        available: f32,
    ) -> egui::Response {
        let axis = divider.axis;
        let grab = ui.style().interaction.resize_grab_radius_side;
        let rect = if axis == 0 {
            Rect::from_x_y_ranges(at - grab..=at + grab, across)
        } else {
            Rect::from_x_y_ranges(across, at - grab..=at + grab)
        };
        let id = ui.scope_id().with(("__divider", divider.name));
        let r = ui.interact(rect, id, egui::Sense::click_and_drag());
        let (min, max) = fit_divider(divider, available);
        if r.double_clicked() {
            self.dirty |= self.saved.sizes.remove(divider.name).is_some();
        } else if r.dragged() {
            if let Some(p) = r.interact_pointer_pos() {
                let size = (p[axis] - start).clamp(min, max);
                self.saved.sizes.insert(divider.name.into(), size);
                ui.ctx().request_repaint();
            }
        }
        if r.drag_stopped() {
            self.dirty = true;
        }
        if r.hovered() || r.dragged() {
            let size = self.divider_fit(divider, available);
            ui.ctx().set_cursor_icon(resize_cursor(axis, size <= min, size >= max));
        }
        paint_line(ui, &r, axis, at, across);
        r.on_hover_text("Drag to resize; double-click to put it back")
    }

    /// The heights of `n` stacked lanes sharing `total` points.
    pub fn stack_heights(&self, stack: &Stack, n: usize, total: f32) -> Vec<f32> {
        let weights = self.saved.shares.get(stack.name).filter(|w| w.len() == n);
        share(weights.map(|w| w.as_slice()), n, total, stack.min)
    }

    /// The lines between `stack`'s lanes, laid out down `rect`: returns
    /// each lane's top and bottom edges (n + 1 of them). Call it after the
    /// widgets under it, so it's the one the pointer finds.
    pub fn stack(&mut self, ui: &Ui, stack: &Stack, n: usize, rect: Rect) -> Vec<f32> {
        let mut heights = self.stack_heights(stack, n, rect.height());
        let min = stack.min.min(rect.height() / n.max(1) as f32);
        let grab = ui.style().interaction.resize_grab_radius_side;
        let mut changed = false;
        let mut stopped = false;
        let mut reset = false;
        let mut y = rect.top();
        for i in 0..n.saturating_sub(1) {
            y += heights[i];
            let hit = Rect::from_x_y_ranges(rect.x_range(), y - grab..=y + grab);
            let id = ui.scope_id().with(("__stack", stack.name, i));
            let r = ui.interact(hit, id, egui::Sense::click_and_drag());
            if r.double_clicked() {
                reset = true;
            } else if r.dragged() {
                let pair = heights[i] + heights[i + 1];
                let top = y - heights[i];
                if let Some(p) = r.interact_pointer_pos() {
                    let a = (p.y - top).clamp(min, (pair - min).max(min));
                    if (a - heights[i]).abs() > f32::EPSILON {
                        heights[i] = a;
                        heights[i + 1] = pair - a;
                        changed = true;
                    }
                }
            }
            stopped |= r.drag_stopped();
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(resize_cursor(1, false, false));
            }
            paint_line(ui, &r, 1, y, rect.x_range());
            r.on_hover_text("Drag to resize these lanes; double-click to make them all the same height");
        }
        if reset {
            self.dirty |= self.saved.shares.remove(stack.name).is_some();
            heights = self.stack_heights(stack, n, rect.height());
        } else if changed {
            self.saved.shares.insert(stack.name.into(), heights.clone());
            ui.ctx().request_repaint();
        }
        if stopped {
            self.dirty = true;
        }
        let mut edges = Vec::with_capacity(n + 1);
        let mut y = rect.top();
        edges.push(y);
        for h in heights {
            y += h;
            edges.push(y);
        }
        edges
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

/// The smallest and largest the part before `divider` can be with
/// `available` points for it and the part after it, as [`fit`] does for panes.
fn fit_divider(divider: &Divider, available: f32) -> (f32, f32) {
    let max = divider.max.min(available - divider.keep).max(0.0);
    let min = divider.min.min(max).max(0.0);
    (min, max.max(min))
}

/// `n` lanes' heights for `total` points: in proportion to `weights` (equal
/// without them), none below `min` while there's room for that.
fn share(weights: Option<&[f32]>, n: usize, total: f32, min: f32) -> Vec<f32> {
    if n == 0 {
        return Vec::new();
    }
    let total = total.max(0.0);
    let min = min.min(total / n as f32);
    let w: Vec<f32> = match weights {
        Some(w) if w.iter().all(|v| v.is_finite() && *v > 0.0) => w.to_vec(),
        _ => vec![1.0; n],
    };
    // Each gets `min`, and the rest is shared in proportion to what each
    // had beyond `min` of its own weight's share.
    let sum: f32 = w.iter().sum();
    let raw: Vec<f32> = w.iter().map(|v| v / sum * total).collect();
    let extra: Vec<f32> = raw.iter().map(|h| (h - min).max(0.0)).collect();
    let extra_sum: f32 = extra.iter().sum();
    let spare = total - min * n as f32;
    if extra_sum <= 0.0 {
        return vec![total / n as f32; n];
    }
    extra.iter().map(|e| min + e / extra_sum * spare).collect()
}

/// The resize cursor for a line on `axis`, pointing only the way it can
/// still go when it's at its smallest or largest (as egui's panels do).
fn resize_cursor(axis: usize, at_min: bool, at_max: bool) -> egui::CursorIcon {
    use egui::CursorIcon as C;
    match (axis, at_min, at_max) {
        (0, true, false) => C::ResizeEast,
        (0, false, true) => C::ResizeWest,
        (0, _, _) => C::ResizeHorizontal,
        (_, true, false) => C::ResizeSouth,
        (_, false, true) => C::ResizeNorth,
        _ => C::ResizeVertical,
    }
}

/// The highlight on a divider's line while it's hovered or dragged, the
/// same as on the panes' edges.
fn paint_line(ui: &Ui, r: &egui::Response, axis: usize, at: f32, across: egui::Rangef) {
    let stroke = ui.resize_line_stroke(r.id, egui::HighlightState::from(r), egui::Stroke::NONE);
    if stroke.width > 0.0 {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, r.id));
        if axis == 0 {
            painter.vline(at, across, stroke);
        } else {
            painter.hline(across, at, stroke);
        }
    }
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
    fn lanes_share_their_height() {
        assert_eq!(share(None, 2, 200.0, 28.0), vec![100.0, 100.0]);
        assert_eq!(share(Some(&[300.0, 100.0]), 2, 200.0, 28.0), vec![150.0, 50.0]);
        // Never below the smallest while there's room for it.
        let h = share(Some(&[1000.0, 1.0]), 2, 200.0, 28.0);
        assert!((h[1] - 28.0).abs() < 0.01 && (h.iter().sum::<f32>() - 200.0).abs() < 0.01, "{h:?}");
        // Cramped: equal.
        assert_eq!(share(Some(&[3.0, 1.0]), 2, 40.0, 28.0), vec![20.0, 20.0]);
        // Saved for another number of lanes, or nonsense: equal.
        assert_eq!(share(Some(&[f32::NAN, 1.0]), 2, 80.0, 10.0), vec![40.0, 40.0]);
        assert!(share(None, 0, 80.0, 10.0).is_empty());
    }

    #[test]
    fn dividers_keep_room_for_the_rest() {
        assert_eq!(fit_divider(&TRACK_HEADERS, 1600.0), (120.0, 520.0));
        assert_eq!(fit_divider(&TRACK_HEADERS, 600.0), (120.0, 360.0));
        assert_eq!(fit_divider(&TRACK_HEADERS, 100.0), (0.0, 0.0));
        let mut layout = Layout::default();
        assert_eq!(layout.divider_fit(&OVERVIEW, 600.0), OVERVIEW.default);
        layout.saved.sizes.insert(OVERVIEW.name.into(), 500.0);
        assert_eq!(layout.divider_fit(&OVERVIEW, 600.0), OVERVIEW.max);
    }

    #[test]
    fn dragging_a_divider_resizes_and_double_click_puts_it_back() {
        let ctx = egui::Context::default();
        let mut layout = Layout::default();
        let x = TRACK_HEADERS.default;
        let run = |layout: &mut Layout, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1200.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let at = layout.divider_fit(&TRACK_HEADERS, 1200.0);
                layout.divider(ui, &TRACK_HEADERS, 0.0, at, egui::Rangef::new(0.0, 600.0), 1200.0);
            });
            out.textures_delta.clear();
        };
        let at = |x: f32| egui::Pos2::new(x, 300.0);
        let press = |p, pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(&mut layout, vec![egui::Event::PointerMoved(at(x))]);
        run(&mut layout, vec![press(at(x), true)]);
        for step in 1..=10 {
            run(&mut layout, vec![egui::Event::PointerMoved(at(x + 10.0 * step as f32))]);
        }
        run(&mut layout, vec![press(at(x + 100.0), false)]);
        assert!((layout.divider_size(&TRACK_HEADERS) - (x + 100.0)).abs() < 1.0, "{:?}", layout.saved.sizes);
        assert!(layout.dirty);
        // Double-click it where it is now.
        let now = x + 100.0;
        for _ in 0..2 {
            run(&mut layout, vec![press(at(now), true)]);
            run(&mut layout, vec![press(at(now), false)]);
        }
        assert_eq!(layout.divider_size(&TRACK_HEADERS), TRACK_HEADERS.default);
    }

    #[test]
    fn dragging_between_lanes_moves_room_from_one_to_the_other() {
        let ctx = egui::Context::default();
        let mut layout = Layout::default();
        let lanes = Rect::from_min_size(egui::Pos2::new(0.0, 100.0), Vec2::new(800.0, 400.0));
        let run = |layout: &mut Layout, events: Vec<egui::Event>| -> Vec<f32> {
            let mut edges = Vec::new();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| edges = layout.stack(ui, &LANES, 2, lanes));
            out.textures_delta.clear();
            edges
        };
        let at = |y: f32| egui::Pos2::new(400.0, y);
        let press = |p, pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(&mut layout, vec![egui::Event::PointerMoved(at(300.0))]);
        run(&mut layout, vec![press(at(300.0), true)]);
        for step in 1..=8 {
            run(&mut layout, vec![egui::Event::PointerMoved(at(300.0 + 10.0 * step as f32))]);
        }
        run(&mut layout, vec![press(at(380.0), false)]);
        let edges = run(&mut layout, vec![]);
        assert_eq!(edges.len(), 3);
        assert!((edges[1] - 380.0).abs() < 1.0 && edges[0] == 100.0 && edges[2] == 500.0, "{edges:?}");
        // Dragging past the bottom stops at the smallest lane.
        run(&mut layout, vec![press(at(380.0), true)]);
        for step in 1..=20 {
            run(&mut layout, vec![egui::Event::PointerMoved(at(380.0 + 20.0 * step as f32))]);
        }
        run(&mut layout, vec![press(at(780.0), false)]);
        let edges = run(&mut layout, vec![]);
        assert!((edges[2] - edges[1] - LANES.min).abs() < 1.0, "{edges:?}");
        // Reset layout makes them equal again.
        layout.reset(&egui::Context::default());
        let edges = run(&mut layout, vec![]);
        assert!((edges[1] - 300.0).abs() < 0.01, "{edges:?}");
    }

    #[test]
    fn closed_panes_and_sizes_round_trip() {
        let mut layout = Layout::default();
        layout.set_open(&MIXER, false);
        layout.saved.sizes.insert(SPLITS.name.into(), 420.0);
        layout.saved.window = Some([1200.0, 800.0]);
        layout.saved.sizes.insert(TRACK_HEADERS.name.into(), 300.0);
        layout.saved.shares.insert(LANES.name.into(), vec![2.0, 1.0]);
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
        assert_eq!(layout.divider_size(&TRACK_HEADERS), TRACK_HEADERS.default);
        assert_eq!(layout.stack_heights(&LANES, 2, 100.0), vec![50.0, 50.0]);
    }
}

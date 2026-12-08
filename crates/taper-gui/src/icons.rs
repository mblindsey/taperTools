//! Delete and remove buttons, the same everywhere in the app.
//!
//! One rule, as in Apple's Human Interface Guidelines, Microsoft's Fluent
//! and Google's Material:
//! - [`delete`], a trash can, deletes something TaperTools made: a split,
//!   an EQ band, a plugin and its settings, a profile.
//! - [`remove`], an ✕, takes something off a list while the thing itself
//!   survives: cover art (the image stays on disk).
//!
//! Buttons on a row are the icon alone, with a tooltip naming the action.
//! A toolbar button that names a whole action ("Delete split (Del)",
//! "Remove selected", "Clear trims") keeps its words. The icons are drawn
//! with lines rather than taken from a font (egui's bundled fonts have no
//! trash can), so they look the same on macOS, Windows and Linux. Any new
//! delete or remove button uses these two.

use eframe::egui::{self, Color32, Pos2, Rect, Response, Role, Sense, Stroke, Ui, Vec2, WidgetInfo};

/// A trash-can button that deletes something. `what` names the action
/// ("Delete this split") for screen readers and tests; the caller adds the
/// tooltip, with `.help(key)` or `.on_hover_text(what)`.
pub fn delete(ui: &mut Ui, what: &str) -> Response {
    icon_button(ui, what, true, paint_trash)
}

/// An ✕ button that takes something off a list without deleting it.
pub fn remove(ui: &mut Ui, what: &str) -> Response {
    icon_button(ui, what, true, paint_cross)
}

/// A ↺ button that puts a value back to where it came from (a track's set
/// back to the setlist's).
pub fn reset(ui: &mut Ui, what: &str) -> Response {
    icon_button(ui, what, false, paint_reset)
}

/// A frameless square icon button the height of a small button. A delete
/// or remove button turns red while the pointer is on it or it has
/// keyboard focus.
fn icon_button(ui: &mut Ui, what: &str, red: bool, paint: fn(&egui::Painter, Rect, Stroke)) -> Response {
    let side = ui.spacing().interact_size.y.min(18.0);
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), what));
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let hot = r.hovered() || r.has_focus();
        if hot {
            ui.painter().rect_filled(rect, 2.0, v.widgets.hovered.weak_bg_fill);
        }
        let color: Color32 = if !ui.is_enabled() {
            v.widgets.noninteractive.fg_stroke.color.gamma_multiply(0.5)
        } else if hot && red {
            v.error_fg_color
        } else if hot {
            v.widgets.hovered.fg_stroke.color
        } else {
            v.widgets.inactive.fg_stroke.color
        };
        paint(ui.painter(), rect.shrink(side * 0.2), Stroke::new(1.3, color));
    }
    r
}

/// A trash can: lid with a handle, and a tapering bin with two ribs.
fn paint_trash(p: &egui::Painter, r: Rect, s: Stroke) {
    let (l, t, w, h) = (r.left(), r.top(), r.width(), r.height());
    let at = |x: f32, y: f32| Pos2::new(l + x * w, t + y * h);
    p.line_segment([at(0.0, 0.18), at(1.0, 0.18)], s);
    p.line(vec![at(0.35, 0.18), at(0.38, 0.0), at(0.62, 0.0), at(0.65, 0.18)], s);
    p.line(vec![at(0.1, 0.18), at(0.18, 1.0), at(0.82, 1.0), at(0.9, 0.18)], s);
    p.line_segment([at(0.4, 0.36), at(0.42, 0.84)], s);
    p.line_segment([at(0.6, 0.36), at(0.58, 0.84)], s);
}

/// An ✕.
fn paint_cross(p: &egui::Painter, r: Rect, s: Stroke) {
    let r = r.shrink(r.width() * 0.08);
    p.line_segment([r.left_top(), r.right_bottom()], s);
    p.line_segment([r.right_top(), r.left_bottom()], s);
}

/// A ↺: most of a circle, with an arrowhead at its open end.
fn paint_reset(p: &egui::Painter, r: Rect, s: Stroke) {
    let c = r.center();
    let rad = r.width() * 0.45;
    let pt = |deg: f32| {
        let a = deg.to_radians();
        Pos2::new(c.x + rad * a.cos(), c.y - rad * a.sin())
    };
    // From the top, counter-clockwise round to the right side.
    let arc: Vec<Pos2> = (0..=14).map(|i| pt(80.0 + i as f32 * 20.0)).collect();
    let tip = pt(80.0);
    p.line(arc, s);
    p.line(vec![tip + Vec2::new(-rad * 0.55, -rad * 0.2), tip, tip + Vec2::new(-rad * 0.15, rad * 0.55)], s);
}

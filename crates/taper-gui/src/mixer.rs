//! Mixer controls in the style of a recording program's mixer: a pan knob,
//! a fader, small lit buttons (mute, solo, polarity, FX), the lane header
//! for a track in the editor, and a channel strip for the editor's mixer
//! dock. The look is drawn here, not taken from egui's widgets, so the
//! strips read the same on any system; its colours come from the theme's
//! desk ([`crate::theme::desk`]).

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use taper_core::effects::{FxGroup, Track};

use crate::help::HelpExt;
use crate::theme::desk;
use crate::typography::TARGET;

/// Colours that tell the tracks apart (lane stripes and strip labels).
pub const TRACK_COLORS: [Color32; 8] = [
    Color32::from_rgb(64, 170, 160),
    Color32::from_rgb(214, 160, 70),
    Color32::from_rgb(140, 120, 210),
    Color32::from_rgb(210, 100, 110),
    Color32::from_rgb(110, 170, 80),
    Color32::from_rgb(80, 140, 210),
    Color32::from_rgb(200, 130, 190),
    Color32::from_rgb(170, 170, 90),
];

pub fn track_color(i: usize) -> Color32 {
    TRACK_COLORS[i % TRACK_COLORS.len()]
}

/// The colour of FX group `g` (from 0): a band on its tracks' headers and
/// strips, so the tracks that share a chain are easy to see.
pub fn group_color(g: usize) -> Color32 {
    // From the other end of the track colours, so the first group and the
    // first track differ.
    TRACK_COLORS[TRACK_COLORS.len() - 1 - g % TRACK_COLORS.len()]
}

/// How a track's lane header or strip is drawn, besides the track itself.
pub struct TrackLook<'a> {
    /// The track's place in the mixer, for its colour.
    pub index: usize,
    pub label: &'a str,
    /// Channels in the recording, for where an unpanned track sits.
    pub total: usize,
    /// Its FX window is open.
    pub fx_open: bool,
    /// Picked, for the tracks' right-click menu.
    pub selected: bool,
    /// The FX group the track is in: its number (from 0) and the group,
    /// whose chain the FX button opens and switches.
    pub group: Option<(usize, &'a mut FxGroup)>,
}

impl TrackLook<'_> {
    /// The name shown: the label, or "Ch 3"; "· mono" when heard as mono.
    fn name(&self, t: &Track) -> String {
        let name = if self.label.is_empty() { format!("Ch {}", t.channel_text()) } else { self.label.to_string() };
        if t.mono {
            format!("{name} · mono")
        } else {
            name
        }
    }
}

const MUTE_ON: Color32 = Color32::from_rgb(215, 75, 65);
const SOLO_ON: Color32 = Color32::from_rgb(230, 190, 50);
const INVERT_ON: Color32 = Color32::from_rgb(120, 150, 230);
/// A strip's and a lane header's panel, and a dimmed one: painted greys
/// (see [`crate::theme::Desk::gray`]).
const PANEL: u8 = 38;
const PANEL_DARK: u8 = 28;

/// Width of a track strip in the dock: room for M, S and Ø at 24 px.
pub const STRIP_W: f32 = 90.0;
/// Width of the master strip.
pub const MASTER_W: f32 = 112.0;

/// `C`, `L40`, `R100`.
pub fn pan_text(pan: f64) -> String {
    match pan {
        x if x.abs() < 0.005 => "C".to_string(),
        x if x < 0.0 => format!("L{:.0}", -x * 100.0),
        x => format!("R{:.0}", x * 100.0),
    }
}

/// `+1.5 dB`, `-inf`.
pub fn db_text(db: f64) -> String {
    if db <= FADER_MIN {
        "-inf".into()
    } else {
        format!("{db:+.1}")
    }
}

/// A small lit button: dark when off, filled with `color` when on.
pub fn lit_button(ui: &mut egui::Ui, on: bool, text: &str, color: Color32, size: Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hover = resp.hovered();
        let fill = match (on, hover) {
            (true, _) => color,
            (false, true) => desk().gray(66),
            (false, false) => desk().gray(52),
        };
        let p = ui.painter();
        p.rect_filled(rect, 3.0, fill);
        p.rect_stroke(rect, 3.0, Stroke::new(1.0, desk().gray(20)), egui::StrokeKind::Inside);
        // Dark text on the lit colour in every theme; when off, the colour
        // itself, deepened on a light desk so it stands out from the button.
        let text_color = match (on, desk().is_light()) {
            (true, _) => Color32::from_gray(15),
            (false, false) => color.gamma_multiply(0.9),
            (false, true) => color.lerp_to_gamma(desk().gray(255), 0.45),
        };
        p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.0), text_color);
    }
    // Named for screen readers (and the tests), as egui's own buttons are.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    resp
}

/// A toggle made of [`lit_button`].
pub fn lit_toggle(ui: &mut egui::Ui, value: &mut bool, text: &str, color: Color32, size: Vec2) -> egui::Response {
    let mut resp = lit_button(ui, *value, text, color, size);
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), *value, text));
    resp
}

/// A power switch for a plugin chain: lit when the chain is on.
pub fn power_toggle(ui: &mut egui::Ui, on: &mut bool, size: Vec2) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let lit = *on;
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::accesskit::Role::CheckBox, ui.is_enabled(), lit, "Plugins on")
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if resp.hovered() { desk().gray(66) } else { desk().gray(52) };
        p.rect_filled(rect, 3.0, fill);
        let c = rect.center();
        let r = rect.height().min(rect.width()) * 0.28;
        let color = if *on { desk().accent } else { desk().gray(120) };
        // A ring open at the top with a line through the gap.
        let pts: Vec<Pos2> = (0..=24)
            .map(|k| {
                let a = -std::f32::consts::FRAC_PI_2 + 0.6 + k as f32 / 24.0 * (std::f32::consts::TAU - 1.2);
                Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.5, color)));
        p.line_segment([Pos2::new(c.x, c.y - r - 1.0), Pos2::new(c.x, c.y - 1.0)], Stroke::new(1.5, color));
    }
    resp
}

/// What the keyboard and a screen reader asked of a hand-drawn slider (a
/// pan knob or fader) this frame.
struct SliderAsk {
    /// Steps up (or down, below 0): arrow keys while it has the focus
    /// (Shift for fine steps), and a screen reader's Increment and Decrement.
    steps: f64,
    /// Shift was held, for fine steps.
    fine: bool,
    /// Home: back to its resting place (centre, 0 dB).
    home: bool,
    /// A value a screen reader set outright.
    set: Option<f64>,
}

/// Reads [`SliderAsk`] for `resp`. While the slider has the keyboard focus
/// it keeps the arrow keys, so they move it rather than the focus.
fn slider_ask(ui: &egui::Ui, resp: &egui::Response) -> SliderAsk {
    use egui::accesskit::{Action, ActionData};
    use egui::Key;
    let focused = resp.has_focus();
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() },
            )
        });
    }
    ui.input(|i| {
        let mut steps = 0.0;
        let mut home = false;
        if focused {
            let up = i.num_presses(Key::ArrowUp) + i.num_presses(Key::ArrowRight);
            let down = i.num_presses(Key::ArrowDown) + i.num_presses(Key::ArrowLeft);
            steps = up as f64 - down as f64;
            home = i.key_pressed(Key::Home);
        }
        steps += i.num_accesskit_action_requests(resp.id, Action::Increment) as f64;
        steps -= i.num_accesskit_action_requests(resp.id, Action::Decrement) as f64;
        let set = i
            .accesskit_action_requests(resp.id, Action::SetValue)
            .filter_map(|r| match r.data {
                Some(ActionData::NumericValue(v)) => Some(v),
                _ => None,
            })
            .last();
        SliderAsk { steps, fine: i.modifiers.shift, home, set }
    })
}

/// Names a hand-drawn slider for screen readers: its `name`, its value
/// (`value` as a number in `range`, read out as `text`) and the actions
/// that move it.
fn describe_slider(
    ui: &egui::Ui,
    resp: &egui::Response,
    name: &str,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    text: String,
) {
    let enabled = ui.is_enabled();
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::slider(enabled, value, name);
        info.current_text_value = Some(text.clone());
        info
    });
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        use egui::accesskit::Action;
        node.set_min_numeric_value(*range.start());
        node.set_max_numeric_value(*range.end());
        node.set_numeric_value_step(step);
        node.add_action(Action::SetValue);
        if value < *range.end() {
            node.add_action(Action::Increment);
        }
        if value > *range.start() {
            node.add_action(Action::Decrement);
        }
    });
}

/// A pan knob: drag up/right for right, down/left for left; double-click
/// for centre. The arc shows where it points from the centre. With the
/// keyboard focus, the arrow keys turn it 5% at a time (Shift: 1%) and
/// Home centres it; a screen reader reads it as `name`, from L100 to R100.
pub fn pan_knob(ui: &mut egui::Ui, pan: &mut f64, diameter: f32, name: &str) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());
    let ask = slider_ask(ui, &resp);
    let step = if ask.fine { 0.01 } else { 0.05 };
    let mut v = *pan;
    if ask.steps != 0.0 {
        v = ((v + ask.steps * step) * 100.0).round() / 100.0;
    }
    if ask.home {
        v = 0.0;
    }
    if let Some(set) = ask.set {
        v = set / 100.0;
    }
    let v = v.clamp(-1.0, 1.0);
    if v != *pan {
        *pan = v;
        resp.mark_changed();
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        let fine = ui.input(|i| i.modifiers.shift);
        let k = if fine { 0.002 } else { 0.01 };
        let v = (*pan + (d.x - d.y) as f64 * k).clamp(-1.0, 1.0);
        if v != *pan {
            *pan = v;
            resp.mark_changed();
        }
    }
    if resp.double_clicked() {
        *pan = 0.0;
        resp.mark_changed();
    }
    if resp.hovered() {
        // The scroll wheel nudges it too.
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            *pan = (*pan + scroll as f64 * 0.002).clamp(-1.0, 1.0);
            resp.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let c = rect.center();
        let r = diameter / 2.0 - 1.0;
        p.circle_filled(c, r, desk().gray(30));
        // Arc from the top (centre) to the value.
        let start = -std::f32::consts::FRAC_PI_2;
        let span = *pan as f32 * 2.4;
        let steps = 16;
        if span.abs() > 0.01 {
            let pts: Vec<Pos2> = (0..=steps)
                .map(|k| {
                    let a = start + span * k as f32 / steps as f32;
                    Pos2::new(c.x + (r - 1.5) * a.cos(), c.y + (r - 1.5) * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, Stroke::new(2.5, desk().accent)));
        }
        let body = if resp.hovered() || resp.dragged() { desk().gray(150) } else { desk().gray(125) };
        p.circle_filled(c, r * 0.62, body);
        p.circle_stroke(c, r * 0.62, Stroke::new(1.0, desk().gray(60)));
        let a = start + span;
        p.line_segment(
            [
                Pos2::new(c.x + r * 0.15 * a.cos(), c.y + r * 0.15 * a.sin()),
                Pos2::new(c.x + r * 0.6 * a.cos(), c.y + r * 0.6 * a.sin()),
            ],
            Stroke::new(2.0, desk().gray(20)),
        );
    }
    let text = match pan_text(*pan).as_str() {
        "C" => "centre".to_string(),
        t if t.starts_with('L') => format!("left {}", &t[1..]),
        t => format!("right {}", &t[1..]),
    };
    describe_slider(ui, &resp, name, (*pan * 100.0).round(), -100.0..=100.0, 5.0, text);
    resp
}

/// Bottom and top of a fader, dB.
pub const FADER_MIN: f64 = -60.0;
pub const FADER_MAX: f64 = 12.0;

/// Fader travel (0 bottom, 1 top) for a level: more room near unity, where
/// small changes matter, than down in the quiet end.
fn fader_pos(db: f64) -> f64 {
    const PTS: [(f64, f64); 4] = [(FADER_MIN, 0.0), (-24.0, 0.3), (0.0, 0.78), (FADER_MAX, 1.0)];
    let db = db.clamp(FADER_MIN, FADER_MAX);
    for w in PTS.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if db <= d1 {
            return p0 + (db - d0) / (d1 - d0) * (p1 - p0);
        }
    }
    1.0
}

fn fader_db(pos: f64) -> f64 {
    const PTS: [(f64, f64); 4] = [(FADER_MIN, 0.0), (-24.0, 0.3), (0.0, 0.78), (FADER_MAX, 1.0)];
    let pos = pos.clamp(0.0, 1.0);
    for w in PTS.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if pos <= p1 {
            return d0 + (pos - p0) / (p1 - p0) * (d1 - d0);
        }
    }
    FADER_MAX
}

/// A vertical fader for a level in dB. Drag the cap (Shift for fine
/// steps), double-click for 0 dB. With the keyboard focus, the arrow keys
/// move it 1 dB at a time (Shift: 0.1 dB) and Home puts it at 0 dB; a
/// screen reader reads it as `name`, in dB.
pub fn fader(ui: &mut egui::Ui, db: &mut f64, size: Vec2, name: &str) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let ask = slider_ask(ui, &resp);
    let mut v = *db;
    if ask.steps != 0.0 {
        v += ask.steps * if ask.fine { 0.1 } else { 1.0 };
    }
    if ask.home {
        v = 0.0;
    }
    if let Some(set) = ask.set {
        v = set;
    }
    let v = (v.clamp(FADER_MIN, FADER_MAX) * 10.0).round() / 10.0;
    if v != *db {
        *db = v;
        resp.mark_changed();
    }
    let cap_h = 22.0;
    let top = rect.top() + cap_h / 2.0;
    let bottom = rect.bottom() - cap_h / 2.0;
    let travel = (bottom - top).max(1.0);
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let dy = -resp.drag_delta().y as f64 / travel as f64 * if fine { 0.2 } else { 1.0 };
        let v = (fader_db(fader_pos(*db) + dy) * 10.0).round() / 10.0;
        if v != *db {
            *db = v;
            resp.mark_changed();
        }
    }
    if resp.double_clicked() {
        *db = 0.0;
        resp.mark_changed();
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            *db = ((*db + scroll as f64 * 0.02).clamp(FADER_MIN, FADER_MAX) * 10.0).round() / 10.0;
            resp.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let x = rect.center().x;
        let groove = Rect::from_min_max(Pos2::new(x - 2.0, top), Pos2::new(x + 2.0, bottom));
        p.rect_filled(groove, 2.0, desk().gray(12));
        // Unity mark.
        let y0 = bottom - fader_pos(0.0) as f32 * travel;
        p.line_segment(
            [Pos2::new(rect.left() + 2.0, y0), Pos2::new(rect.right() - 2.0, y0)],
            Stroke::new(1.0, desk().gray(90)),
        );
        let y = bottom - fader_pos(*db) as f32 * travel;
        let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(rect.width().min(26.0), cap_h));
        let body = if resp.hovered() || resp.dragged() { desk().gray(185) } else { desk().gray(160) };
        p.rect_filled(cap, 3.0, body);
        p.rect_stroke(cap, 3.0, Stroke::new(1.0, desk().gray(40)), egui::StrokeKind::Inside);
        p.line_segment(
            [Pos2::new(cap.left() + 3.0, y), Pos2::new(cap.right() - 3.0, y)],
            Stroke::new(2.0, desk().gray(30)),
        );
    }
    let text = if *db <= FADER_MIN { "off".to_string() } else { format!("{:+.1} dB", *db) };
    describe_slider(ui, &resp, name, *db, FADER_MIN..=FADER_MAX, 1.0, text);
    resp
}

/// What a lane header or strip asks for.
#[derive(Default)]
pub struct StripAction {
    /// A mixer setting changed (the mixer should be turned on).
    pub changed: bool,
    /// Open this track's FX window (its group's, for a track in a group).
    pub open_fx: bool,
    /// The header's or name plate's own area, for picking the track with a
    /// click and its right-click menu.
    pub pick: Option<egui::Response>,
}

impl StripAction {
    fn take(&mut self, r: &egui::Response) {
        self.changed |= r.changed();
    }
}

/// What an FX button's tooltip adds under its help: how many plugins the
/// chain has, and whose chain it is for a track in a group.
pub fn fx_count_text(plugins: usize, group: Option<&str>) -> String {
    let count = match plugins {
        0 => "No plugins yet".to_string(),
        1 => "1 plugin".to_string(),
        n => format!("{n} plugins"),
    };
    match group {
        Some(name) => format!("{count} in {name}'s shared chain."),
        None => format!("{count} in this chain."),
    }
}

/// The FX button with its chain switch beside it, `h` tall: the track's
/// own chain, or its group's (lit in the group's colour). It always says
/// "FX"; its tooltip says how many plugins the chain has, and a screen
/// reader hears the group's name.
fn fx_buttons(ui: &mut egui::Ui, t: &mut Track, look: &mut TrackLook, act: &mut StripAction, w: f32, h: f32) {
    let fx_open = look.fx_open;
    let (plugins, bypass, name, color, help, group) = match &mut look.group {
        Some((g, group)) => (
            group.plugins.len(),
            &mut group.fx_bypass,
            format!("FX, {}", group.name),
            group_color(*g),
            "mixer.fx_group",
            Some(group.name.clone()),
        ),
        None => (t.plugins.len(), &mut t.fx_bypass, "FX".to_string(), desk().accent, "mixer.fx", None),
    };
    let lit = fx_open || (plugins > 0 && !*bypass);
    if lit_button(ui, lit, "FX", color, Vec2::new(w, h))
        .accessible_name(name)
        .help(help)
        .on_hover_text(fx_count_text(plugins, group.as_deref()))
        .clicked()
    {
        act.open_fx = true;
    }
    let mut on = !*bypass;
    let r = power_toggle(ui, &mut on, Vec2::splat(h)).help("mixer.fx_power");
    if r.changed() {
        *bypass = !on;
    }
    act.take(&r);
}

/// Mute, solo and polarity.
fn msp_buttons(ui: &mut egui::Ui, t: &mut Track, act: &mut StripAction, size: Vec2) {
    let r = lit_toggle(ui, &mut t.mute, "M", MUTE_ON, size).accessible_name("Mute").help("process.mute");
    act.take(&r);
    let r = lit_toggle(ui, &mut t.solo, "S", SOLO_ON, size).accessible_name("Solo").help("process.solo");
    act.take(&r);
    let r =
        lit_toggle(ui, &mut t.invert, "Ø", INVERT_ON, size).accessible_name("Invert polarity").help("process.invert");
    act.take(&r);
}

/// The controls at the left end of a track's lane in the editor: name,
/// mute, solo, polarity, FX, pan and level. `rect` is the header's area
/// (both lanes of a stereo track whose channels are side by side). Click
/// the header's background to pick the track; right-click for the tracks'
/// menu (see [`crate::tracks`]).
pub fn lane_header(ui: &mut egui::Ui, rect: Rect, t: &mut Track, mut look: TrackLook, dim: bool) -> StripAction {
    let mut act = StripAction::default();
    // A group named after the track, so a screen reader says which track
    // its Mute, Solo, pan and gain belong to.
    let name = look.name(t);
    let mut group = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .accessibility_role(egui::accesskit::Role::Group)
            .accessibility_label(format!("Track {} {name}", t.channel_text())),
    );
    let ui = &mut group;
    // First, so the buttons drawn over it get their own clicks.
    let pick = ui.interact(rect, ui.scope_id().with(("lane-pick", look.index)), Sense::click()).help("tracks.pick");
    let painter = ui.painter_at(rect);
    let shade = match (look.selected, dim) {
        (true, _) => desk().gray(PANEL + 16),
        (false, true) => desk().gray(PANEL_DARK),
        (false, false) => desk().gray(PANEL),
    };
    painter.rect_filled(rect, 0.0, shade);
    painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(5.0, rect.height())), 0.0, track_color(look.index));
    if let Some((g, _)) = &look.group {
        painter.rect_filled(
            Rect::from_min_size(rect.min + Vec2::new(5.0, 0.0), Vec2::new(3.0, rect.height())),
            0.0,
            group_color(*g),
        );
    }
    if look.selected {
        painter.rect_stroke(rect.shrink(1.0), 0.0, Stroke::new(1.5, desk().accent), egui::StrokeKind::Inside);
    }
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, desk().gray(18)));
    act.pick = Some(pick);
    let inner = Rect::from_min_max(rect.min + Vec2::new(10.0, 2.0), rect.max - Vec2::new(6.0, 2.0));
    // The row of controls is as tall as the lane allows, up to the full
    // size: many tracks in a short window squeeze every lane below it, and
    // the controls get smaller rather than disappear.
    let row_h = inner.height().min(TARGET).floor();
    if row_h < LANE_ROW_MIN {
        // Too short even for small buttons: the track's number and name,
        // so the lane still says whose it is (and a click still picks it).
        painter.text(
            Pos2::new(inner.left(), rect.center().y),
            Align2::LEFT_CENTER,
            format!("{}  {name}", t.channel_text()),
            FontId::proportional(inner.height().clamp(8.0, 12.0)),
            track_color(look.index),
        );
        return act;
    }
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    // The header is as wide and tall as the user made it: what doesn't fit
    // is cut off at its edge rather than drawn over the waveform.
    child.shrink_clip_rect(rect);
    let ui = &mut child;
    crate::typography::compact(ui);
    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
    let tall = inner.height() >= 2.0 * TARGET + 4.0;
    // The name gets the room a header wider than its starting width adds
    // (less the room a stereo track's longer number takes).
    let number = t.channel_text();
    let name_w = 62.0 + (rect.width() - 250.0).max(0.0) - 7.0 * (number.len() as f32 - 1.0);
    ui.horizontal(|ui| {
        // Not selectable text, so a click on the number or name picks the
        // track, as a click anywhere else on the header does.
        ui.add(
            egui::Label::new(egui::RichText::new(&number).monospace().strong().color(track_color(look.index)))
                .selectable(false),
        );
        ui.add_sized(
            [name_w.max(20.0), row_h.min(18.0)],
            egui::Label::new(egui::RichText::new(&name).strong()).truncate().selectable(false),
        )
        .help("mixer.track_name");
        msp_buttons(ui, t, &mut act, Vec2::splat(row_h));
        if !tall {
            fx_buttons(ui, t, &mut look, &mut act, 34.0, row_h);
        }
    });
    if tall {
        ui.horizontal(|ui| {
            let mut pan = t.pan.unwrap_or_else(|| t.default_pan(look.total));
            let balance = t.is_stereo() && !t.mono;
            let r = pan_knob(ui, &mut pan, TARGET, if balance { "Balance" } else { "Pan" }).help(if balance {
                "process.balance"
            } else {
                "process.pan"
            });
            if r.changed() {
                t.pan = Some(pan);
            }
            act.take(&r);
            ui.add_sized([30.0, TARGET], egui::Label::new(egui::RichText::new(pan_text(pan)).monospace().small()));
            let r = ui
                .add(
                    egui::DragValue::new(&mut t.gain_db)
                        .range(FADER_MIN..=FADER_MAX)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .suffix(" dB"),
                )
                .accessible_name("Gain")
                .help("process.gain");
            act.take(&r);
            fx_buttons(ui, t, &mut look, &mut act, 34.0, TARGET);
        });
    }
    act
}

/// The shortest a lane header's row of controls gets (when many tracks
/// share a short window) before it shows only the track's name.
pub const LANE_ROW_MIN: f32 = 14.0;

/// Gap between the parts of a strip.
const GAP: f32 = 3.0;
/// Height of a strip's name plate at its foot.
const FOOT_H: f32 = 18.0;
/// Room above a strip's controls and below them, over its name plate.
const PAD_TOP: f32 = 4.0;
/// A track strip's parts above its fader: pan knob, pan readout, FX row.
const KNOB: f32 = 26.0;
const PAN_TEXT_H: f32 = 12.0;
const ROW_H: f32 = TARGET;
/// A track strip's parts below its fader: level readout, M/S/Ø.
const READOUT_H: f32 = TARGET;
const MSP_H: f32 = TARGET;

/// The fixed parts of a track strip, top to bottom, without its fader.
const TRACK_FIXED_H: f32 =
    PAD_TOP + KNOB + GAP + PAN_TEXT_H + GAP + ROW_H + GAP + GAP + READOUT_H + GAP + MSP_H + GAP + FOOT_H;
/// The fixed parts of the master strip: its two rows of buttons and its
/// name plate.
const MASTER_FIXED_H: f32 = PAD_TOP + ROW_H + GAP + ROW_H + GAP + 4.0 + GAP + FOOT_H;

/// The shortest a strip can be: every button, readout and name keeps its
/// size and place, and only the fader and meter get shorter, down to the
/// shortest meter. The dock is never smaller than this; when the window
/// leaves it less room, the strips keep this height and the dock scrolls,
/// as a mixing desk program's mixer does, rather than the parts sliding
/// over each other.
pub const STRIP_MIN_H: f32 = {
    let track = TRACK_FIXED_H + crate::editor::meter::TrackMeter::MIN_H;
    let master = MASTER_FIXED_H + crate::editor::meter::Meter::VERTICAL_MIN_H;
    if track > master {
        track
    } else {
        master
    }
};

/// A strip's name plate, painted at the foot of `rect`: `name` shortened
/// with "…" when it's wider than the strip, the whole name on hover.
fn name_plate(ui: &mut egui::Ui, rect: Rect, name: &str, fill: Color32, ink: Color32) -> egui::Response {
    let foot = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - FOOT_H), rect.max);
    ui.painter_at(rect).rect_filled(foot, 3.0, fill);
    let mut plate = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(foot.shrink2(Vec2::new(4.0, 0.0)))
            .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    plate.shrink_clip_rect(foot);
    plate.add(
        egui::Label::new(egui::RichText::new(name).font(FontId::proportional(11.0)).color(ink))
            .truncate()
            .selectable(false),
    )
}

/// One track's strip in the mixer dock: name, pan, FX, fader beside the
/// meter, level readout, and mute/solo/polarity.
///
/// The strip is `height` tall (at least [`STRIP_MIN_H`]). Its parts are
/// laid out from both ends, like a hardware channel strip: pan and FX at
/// the top, then the level readout, M/S/Ø and the name plate fixed at the
/// foot; the fader and meter take what's between, so a shorter dock makes
/// only them shorter and nothing ever covers the name. Click the name
/// plate to pick the track; right-click it for the tracks' menu.
pub fn track_strip(
    ui: &mut egui::Ui,
    t: &mut Track,
    mut look: TrackLook,
    meter: &mut crate::editor::meter::TrackMeter,
    height: f32,
) -> StripAction {
    let mut act = StripAction::default();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(STRIP_W, height.max(STRIP_MIN_H)), Sense::hover());
    // A group named after the track, as the lane headers are.
    let mut group = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .accessibility_role(egui::accesskit::Role::Group)
            .accessibility_label(format!("Strip {} {}", t.channel_text(), look.name(t))),
    );
    let ui = &mut group;
    ui.painter_at(rect).rect_filled(rect, 3.0, desk().gray(if look.selected { PANEL + 16 } else { PANEL }));
    if let Some((g, _)) = &look.group {
        ui.painter_at(rect).rect_filled(
            Rect::from_min_size(rect.min, Vec2::new(rect.width(), 3.0)),
            egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 },
            group_color(*g),
        );
    }
    if look.selected {
        ui.painter_at(rect).rect_stroke(
            rect.shrink(1.0),
            3.0,
            Stroke::new(1.5, desk().accent),
            egui::StrokeKind::Inside,
        );
    }
    let foot = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - FOOT_H), rect.max);
    act.pick = Some(ui.interact(foot, ui.scope_id().with(("strip-pick", look.index)), Sense::click()));
    name_plate(
        ui,
        rect,
        &format!("{} {}", t.channel_text(), look.name(t)),
        track_color(look.index).gamma_multiply(0.75),
        Color32::from_gray(15),
    )
    .help("mixer.track_name");
    let inner = Rect::from_min_max(
        rect.min + Vec2::new(4.0, PAD_TOP),
        Pos2::new(rect.right() - 4.0, rect.bottom() - FOOT_H - GAP),
    );
    let foot_controls =
        Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - READOUT_H - GAP - MSP_H), inner.max);
    let upper = Rect::from_min_max(inner.min, Pos2::new(inner.right(), foot_controls.top() - GAP));

    // Pan and FX at the top, the fader and meter filling the rest.
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(upper).layout(egui::Layout::top_down(egui::Align::Center)));
    child.shrink_clip_rect(upper);
    let ui_top = &mut child;
    ui_top.spacing_mut().item_spacing = Vec2::new(GAP, GAP);
    let mut pan = t.pan.unwrap_or_else(|| t.default_pan(look.total));
    let balance = t.is_stereo() && !t.mono;
    let r = pan_knob(ui_top, &mut pan, KNOB, if balance { "Balance" } else { "Pan" }).help(if balance {
        "process.balance"
    } else {
        "process.pan"
    });
    if r.changed() {
        t.pan = Some(pan);
    }
    act.take(&r);
    ui_top.add_sized(
        [upper.width(), PAN_TEXT_H],
        egui::Label::new(egui::RichText::new(pan_text(pan)).monospace().small()).selectable(false),
    );
    ui_top.horizontal(|ui| {
        ui.add_space(1.0);
        fx_buttons(ui, t, &mut look, &mut act, inner.width() - TARGET - 2.0 * GAP, TARGET);
    });
    let fh = ui_top.available_height().max(crate::editor::meter::TrackMeter::MIN_H);
    ui_top.horizontal(|ui| {
        let r = fader(ui, &mut t.gain_db, Vec2::new(30.0, fh), "Fader").help("mixer.fader");
        act.take(&r);
        meter.show(ui, fh, "Level");
    });

    // Level readout and M/S/Ø, fixed just above the name plate.
    let mut child = ui
        .new_child(egui::UiBuilder::new().max_rect(foot_controls).layout(egui::Layout::top_down(egui::Align::Center)));
    child.shrink_clip_rect(foot_controls);
    let ui_foot = &mut child;
    ui_foot.spacing_mut().item_spacing = Vec2::new(GAP, GAP);
    let r = ui_foot
        .add_sized(
            [inner.width() - 12.0, READOUT_H],
            egui::DragValue::new(&mut t.gain_db)
                .range(FADER_MIN..=FADER_MAX)
                .speed(0.1)
                .custom_formatter(|v, _| db_text(v)),
        )
        .accessible_name("Gain")
        .help("process.gain");
    act.take(&r);
    ui_foot.horizontal(|ui| {
        ui.add_space(2.0);
        msp_buttons(ui, t, &mut act, Vec2::new(TARGET, MSP_H));
    });
    act
}

/// What the master strip shows and changes.
pub struct MasterStrip<'a> {
    pub gain_db: &'a mut f64,
    pub mono: &'a mut bool,
    pub fx_on: &'a mut bool,
    pub fx_count: usize,
    pub fx_open: bool,
}

/// The master strip: the output's level, mono switch, FX chain and the
/// stereo meter with clip lights. Like [`track_strip`], it's at least
/// [`STRIP_MIN_H`] tall and only its fader and meter shrink.
pub fn master_strip(
    ui: &mut egui::Ui,
    m: MasterStrip<'_>,
    meter: &mut crate::editor::meter::Meter,
    height: f32,
) -> StripAction {
    let mut act = StripAction::default();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(MASTER_W, height.max(STRIP_MIN_H)), Sense::hover());
    let mut group = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .accessibility_role(egui::accesskit::Role::Group)
            .accessibility_label("Master strip"),
    );
    let ui = &mut group;
    ui.painter_at(rect).rect_filled(rect, 3.0, desk().gray(44));
    name_plate(ui, rect, "MASTER", desk().gray(70), desk().gray(230));
    let inner = Rect::from_min_max(
        rect.min + Vec2::new(4.0, PAD_TOP),
        Pos2::new(rect.right() - 4.0, rect.bottom() - FOOT_H - GAP),
    );
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Center)));
    child.shrink_clip_rect(inner);
    let ui = &mut child;
    ui.spacing_mut().item_spacing = Vec2::new(GAP, GAP);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        let r = lit_toggle(ui, m.mono, "Mono", INVERT_ON, Vec2::new(44.0, ROW_H)).help("process.mono");
        act.take(&r);
        let lit = m.fx_open || (m.fx_count > 0 && *m.fx_on);
        if lit_button(ui, lit, "FX", desk().accent, Vec2::new(32.0, ROW_H))
            .help("mixer.master_fx")
            .on_hover_text(fx_count_text(m.fx_count, None))
            .clicked()
        {
            act.open_fx = true;
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        let r = power_toggle(ui, m.fx_on, Vec2::splat(TARGET)).help("mixer.fx_power");
        act.take(&r);
        let r = ui
            .add_sized(
                [60.0, ROW_H],
                egui::DragValue::new(m.gain_db)
                    .range(-24.0..=24.0)
                    .speed(0.1)
                    .custom_formatter(|v, _| format!("{v:+.1} dB")),
            )
            .accessible_name("Master gain")
            .help("mixer.master_gain");
        act.take(&r);
    });
    let fh = (ui.available_height() - 4.0).max(crate::editor::meter::Meter::VERTICAL_MIN_H);
    ui.horizontal(|ui| {
        let r = fader(ui, m.gain_db, Vec2::new(30.0, fh), "Master fader").help("mixer.master_gain");
        act.take(&r);
        meter.show_vertical(ui, fh);
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_mapping_round_trips() {
        for db in [-60.0, -40.0, -24.0, -6.0, 0.0, 3.0, 12.0] {
            assert!((fader_db(fader_pos(db)) - db).abs() < 1e-9, "{db}");
        }
        assert!(fader_pos(-100.0) == 0.0 && fader_pos(40.0) == 1.0);
        assert_eq!(pan_text(0.0), "C");
        assert_eq!(pan_text(-0.4), "L40");
        assert_eq!(pan_text(1.0), "R100");
    }
}

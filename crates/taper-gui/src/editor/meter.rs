//! Peak level meters for playback, with clip lights.
//!
//! Digital peak meter behaviour (IEC 60268-18): the bar jumps up at once
//! and falls back 20 dB in 1.7 s; a hold line stays at the latest peak for
//! a moment. The number beside each bar is the highest peak since the
//! meters were last reset, and the CLIP light stays on until it's clicked,
//! so a clip that flashed past while you looked away isn't missed.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use crate::help::HelpExt;

/// Bottom of the scale, dBFS.
pub const FLOOR_DB: f32 = -60.0;
/// Fall rate: 20 dB in 1.7 s.
const FALL_DB_PER_SEC: f32 = 20.0 / 1.7;
const HOLD: Duration = Duration::from_millis(1500);

const GREEN: Color32 = Color32::from_rgb(60, 180, 90);
const YELLOW: Color32 = Color32::from_rgb(220, 200, 60);
const ORANGE: Color32 = Color32::from_rgb(235, 130, 40);
pub const CLIP_RED: Color32 = Color32::from_rgb(230, 50, 50);

pub struct Meter {
    level: [f32; 2],
    hold: [f32; 2],
    hold_until: [Instant; 2],
    /// Highest peak since reset, dBFS.
    max: [f32; 2],
    clip: [bool; 2],
    /// Clip counts already shown (the player counts up from 0).
    seen: [u64; 2],
    last: Instant,
}

impl Default for Meter {
    fn default() -> Self {
        let now = Instant::now();
        Meter {
            level: [FLOOR_DB; 2],
            hold: [FLOOR_DB; 2],
            hold_until: [now; 2],
            max: [f32::NEG_INFINITY; 2],
            clip: [false; 2],
            seen: [0; 2],
            last: now,
        }
    }
}

fn to_db(v: f32) -> f32 {
    if v > 0.0 {
        20.0 * v.log10()
    } else {
        f32::NEG_INFINITY
    }
}

impl Meter {
    /// Clear the peak numbers and clip lights.
    pub fn reset(&mut self) {
        self.max = [f32::NEG_INFINITY; 2];
        self.clip = [false; 2];
    }

    #[cfg(test)]
    fn clipped(&self) -> bool {
        self.clip[0] || self.clip[1]
    }

    /// Take in the peaks (linear) since the last update and the player's
    /// running clip counts. Returns true while the bars are still moving.
    pub fn update(&mut self, peaks: [f32; 2], clip_counts: [u64; 2]) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.5);
        self.last = now;
        for c in 0..2 {
            let db = to_db(peaks[c]);
            self.max[c] = self.max[c].max(db);
            let input = db.max(FLOOR_DB);
            self.level[c] = (self.level[c] - FALL_DB_PER_SEC * dt).max(input).max(FLOOR_DB);
            if input >= self.hold[c] {
                self.hold[c] = input;
                self.hold_until[c] = now + HOLD;
            } else if now > self.hold_until[c] {
                self.hold[c] = (self.hold[c] - FALL_DB_PER_SEC * dt).max(self.level[c]);
            }
            if clip_counts[c] < self.seen[c] {
                // A new player: its count starts again.
                self.seen[c] = 0;
            }
            if clip_counts[c] > self.seen[c] {
                self.clip[c] = true;
            }
            self.seen[c] = clip_counts[c];
        }
        self.level.iter().chain(&self.hold).any(|&l| l > FLOOR_DB)
    }

    /// Draw two horizontal bars (L and R) with a dB scale, peak numbers and
    /// clip lights. Clicking a number or a light resets them.
    pub fn show(&mut self, ui: &mut egui::Ui, bar_width: f32) {
        let bar_h = 10.0;
        let gap = 3.0;
        let label_w = 12.0;
        let num_w = 44.0;
        let clip_w = 34.0;
        let scale_h = 12.0;
        let size = Vec2::new(label_w + bar_width + 4.0 + num_w + clip_w, bar_h * 2.0 + gap + scale_h);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(rect);
        let bar_left = rect.left() + label_w;
        let x_of = |db: f32| bar_left + ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * bar_width;
        for c in 0..2 {
            let top = rect.top() + c as f32 * (bar_h + gap);
            painter.text(
                Pos2::new(rect.left(), top + bar_h / 2.0),
                Align2::LEFT_CENTER,
                if c == 0 { "L" } else { "R" },
                FontId::monospace(9.0),
                Color32::GRAY,
            );
            let bar = Rect::from_min_size(Pos2::new(bar_left, top), Vec2::new(bar_width, bar_h));
            painter.rect_filled(bar, 1.0, Color32::from_gray(30));
            // Zones: green to -18 dBFS, yellow to -6, orange above.
            let level = self.level[c];
            for (from, to, color) in [(FLOOR_DB, -18.0, GREEN), (-18.0, -6.0, YELLOW), (-6.0, 0.0, ORANGE)] {
                if level > from {
                    let r = Rect::from_min_max(Pos2::new(x_of(from), top), Pos2::new(x_of(level.min(to)), top + bar_h));
                    painter.rect_filled(r, 0.0, color);
                }
            }
            if self.hold[c] > FLOOR_DB {
                let x = x_of(self.hold[c]);
                let color = if self.hold[c] >= -0.01 { CLIP_RED } else { Color32::WHITE };
                painter.line_segment([Pos2::new(x, top), Pos2::new(x, top + bar_h)], Stroke::new(2.0, color));
            }
            // Highest peak since reset.
            let m = self.max[c];
            let text = if m.is_finite() { format!("{m:+.1}") } else { "-inf".into() };
            painter.text(
                Pos2::new(bar.right() + 4.0 + num_w - 4.0, top + bar_h / 2.0),
                Align2::RIGHT_CENTER,
                text,
                FontId::monospace(10.0),
                if m >= -0.01 { CLIP_RED } else { Color32::LIGHT_GRAY },
            );
            // Clip light: with the word on it, so it doesn't rely on colour.
            let led = Rect::from_min_size(Pos2::new(rect.right() - clip_w + 2.0, top), Vec2::new(clip_w - 2.0, bar_h));
            let on = self.clip[c];
            painter.rect_filled(led, 2.0, if on { CLIP_RED } else { Color32::from_gray(40) });
            painter.text(
                led.center(),
                Align2::CENTER_CENTER,
                "CLIP",
                FontId::monospace(8.0),
                if on { Color32::WHITE } else { Color32::from_gray(90) },
            );
        }
        // Scale.
        let st = rect.top() + bar_h * 2.0 + gap + 1.0;
        for db in [-60.0f32, -48.0, -36.0, -24.0, -18.0, -12.0, -6.0, -3.0, 0.0] {
            let x = x_of(db);
            painter.line_segment([Pos2::new(x, st), Pos2::new(x, st + 2.0)], Stroke::new(1.0, Color32::GRAY));
            // -3 is too close to its neighbours for a label at this size.
            if db == -3.0 {
                continue;
            }
            let align = if db == 0.0 { Align2::RIGHT_TOP } else { Align2::CENTER_TOP };
            painter.text(
                Pos2::new(x, st + 2.0),
                align,
                format!("{}", db as i32),
                FontId::monospace(9.0),
                Color32::GRAY,
            );
        }
        // The numbers and lights on the right: click to reset, with their own help.
        let reset_rect = Rect::from_min_max(Pos2::new(bar_left + bar_width, rect.top()), rect.max);
        let reset = ui.interact(reset_rect, resp.id.with("reset"), Sense::click()).help("editor.clip_light");
        if reset.clicked() {
            self.reset();
        }
        resp.help("editor.meters");
    }
}

/// Where `db` sits on a vertical bar from `bottom` up to `top`.
fn y_of(db: f32, top: f32, bottom: f32) -> f32 {
    bottom - ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * (bottom - top)
}

/// Fill a vertical bar up to `level` dB in the green/yellow/orange zones,
/// with a hold line.
fn paint_vbar(painter: &egui::Painter, bar: Rect, level: f32, hold: f32) {
    painter.rect_filled(bar, 1.0, Color32::from_gray(22));
    let (t, b) = (bar.top(), bar.bottom());
    for (from, to, color) in [(FLOOR_DB, -18.0, GREEN), (-18.0, -6.0, YELLOW), (-6.0, 0.0, ORANGE)] {
        if level > from {
            let r = Rect::from_min_max(
                Pos2::new(bar.left(), y_of(level.min(to), t, b)),
                Pos2::new(bar.right(), y_of(from, t, b)),
            );
            painter.rect_filled(r, 0.0, color);
        }
    }
    if hold > FLOOR_DB {
        let y = y_of(hold, t, b);
        let color = if hold >= -0.01 { CLIP_RED } else { Color32::WHITE };
        painter.line_segment([Pos2::new(bar.left(), y), Pos2::new(bar.right(), y)], Stroke::new(2.0, color));
    }
}

/// dB marks beside a vertical bar.
fn paint_vscale(painter: &egui::Painter, x: f32, top: f32, bottom: f32, align: Align2) {
    // As many marks as fit without crowding.
    let marks: &[f32] = if bottom - top > 220.0 {
        &[0.0, -6.0, -12.0, -18.0, -24.0, -36.0, -48.0]
    } else if bottom - top > 120.0 {
        &[0.0, -12.0, -24.0, -36.0, -48.0]
    } else {
        &[0.0, -24.0, -48.0]
    };
    for &db in marks {
        painter.text(
            Pos2::new(x, y_of(db, top, bottom)),
            align,
            format!("{}", -(db as i32)),
            FontId::monospace(8.0),
            Color32::from_gray(130),
        );
    }
}

impl Meter {
    /// The two bars standing up, for the master strip: peak numbers on top,
    /// clip lights below. Clicking a number or light resets them.
    pub fn show_vertical(&mut self, ui: &mut egui::Ui, height: f32) {
        let bar_w = 10.0;
        let scale_w = 14.0;
        let num_h = 12.0;
        let led_h = 11.0;
        let size = Vec2::new(bar_w * 2.0 + 6.0 + scale_w * 2.0, height.max(80.0));
        let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(rect);
        let top = rect.top() + num_h + 2.0;
        let bottom = rect.bottom() - led_h - 3.0;
        let left = rect.left() + scale_w;
        for c in 0..2 {
            let x = left + c as f32 * (bar_w + 6.0);
            let bar = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + bar_w, bottom));
            paint_vbar(&painter, bar, self.level[c], self.hold[c]);
            let m = self.max[c];
            let text = if m.is_finite() { format!("{:.0}", m) } else { "-".into() };
            painter.text(
                Pos2::new(bar.center().x, rect.top()),
                Align2::CENTER_TOP,
                text,
                FontId::monospace(9.0),
                if m >= -0.01 { CLIP_RED } else { Color32::LIGHT_GRAY },
            );
            let led = Rect::from_min_size(Pos2::new(x - 1.0, rect.bottom() - led_h), Vec2::new(bar_w + 2.0, led_h));
            let on = self.clip[c];
            painter.rect_filled(led, 2.0, if on { CLIP_RED } else { Color32::from_gray(40) });
            painter.text(
                led.center(),
                Align2::CENTER_CENTER,
                if c == 0 { "L" } else { "R" },
                FontId::monospace(8.0),
                if on { Color32::WHITE } else { Color32::from_gray(110) },
            );
        }
        paint_vscale(&painter, rect.left() + scale_w - 2.0, top, bottom, Align2::RIGHT_CENTER);
        paint_vscale(&painter, left + 2.0 * bar_w + 8.0, top, bottom, Align2::LEFT_CENTER);
        let num = Rect::from_min_size(rect.min, Vec2::new(rect.width(), num_h));
        let led = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - led_h), rect.max);
        for (i, r) in [num, led].into_iter().enumerate() {
            if ui.interact(r, resp.id.with(("reset", i)), Sense::click()).help("editor.clip_light").clicked() {
                self.reset();
            }
        }
        resp.help("mixer.master_meter");
    }
}

/// A single bar for a track's strip: the channel's level after the track's
/// gain, mute and solo. Same ballistics as [`Meter`]; the light shows the
/// track reached full scale (click it to reset).
pub struct TrackMeter {
    level: f32,
    hold: f32,
    hold_until: Instant,
    over: bool,
    last: Instant,
}

impl Default for TrackMeter {
    fn default() -> Self {
        let now = Instant::now();
        TrackMeter { level: FLOOR_DB, hold: FLOOR_DB, hold_until: now, over: false, last: now }
    }
}

impl TrackMeter {
    /// Take in the peak (linear) since the last update. True while moving.
    pub fn update(&mut self, peak: f32) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.5);
        self.last = now;
        let db = to_db(peak);
        if db >= -0.01 {
            self.over = true;
        }
        let input = db.max(FLOOR_DB);
        self.level = (self.level - FALL_DB_PER_SEC * dt).max(input).max(FLOOR_DB);
        if input >= self.hold {
            self.hold = input;
            self.hold_until = now + HOLD;
        } else if now > self.hold_until {
            self.hold = (self.hold - FALL_DB_PER_SEC * dt).max(self.level);
        }
        self.level > FLOOR_DB || self.hold > FLOOR_DB
    }

    /// Turn the clip light on (a clip counted elsewhere).
    pub fn light(&mut self) {
        self.over = true;
    }

    /// Turn the clip light off.
    pub fn reset(&mut self) {
        self.over = false;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, height: f32) -> egui::Response {
        self.show_with_help(ui, height, "mixer.track_meter")
    }

    /// [`show`](Self::show) with another tooltip (the Record tab's inputs).
    pub fn show_with_help(&mut self, ui: &mut egui::Ui, height: f32, help: &str) -> egui::Response {
        let bar_w = 8.0;
        let led_h = 8.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(bar_w + 12.0, height.max(60.0)), Sense::click());
        let painter = ui.painter_at(rect);
        let bar = Rect::from_min_max(
            Pos2::new(rect.left(), rect.top() + led_h + 2.0),
            Pos2::new(rect.left() + bar_w, rect.bottom()),
        );
        paint_vbar(&painter, bar, self.level, self.hold);
        paint_vscale(&painter, bar.right() + 2.0, bar.top(), bar.bottom(), Align2::LEFT_CENTER);
        let led = Rect::from_min_size(rect.min, Vec2::new(bar_w, led_h));
        painter.rect_filled(led, 2.0, if self.over { CLIP_RED } else { Color32::from_gray(40) });
        if resp.clicked() {
            self.over = false;
        }
        resp.help(help)
    }
}

/// Full scale for a 16-bit file (32767/32768): the loudest value most
/// recordings can hold. 24-bit and float full scale is at or above it.
pub const FULL_SCALE: f32 = 32767.0 / 32768.0;

/// Tracks runs of full-scale samples per channel, for the clip lights of
/// playback (the player) and of recording inputs (the Record tab).
pub struct ClipWatch {
    /// Full-scale (or louder) samples in a row, per channel.
    run: Vec<u32>,
    /// This run has been counted already.
    counted: Vec<bool>,
}

impl ClipWatch {
    pub fn new(channels: usize) -> ClipWatch {
        ClipWatch { run: vec![0; channels], counted: vec![false; channels] }
    }

    /// Feed one sample of channel `c` (before any clamping). True when it
    /// makes a clip: the third full-scale sample in a row (the usual digital
    /// meter "over"), or any sample louder than full scale (which a player
    /// is about to flatten, and an integer file can't hold). Each run counts
    /// once.
    pub fn is_clip(&mut self, c: usize, v: f32) -> bool {
        let a = v.abs();
        if a < FULL_SCALE {
            self.run[c] = 0;
            self.counted[c] = false;
            return false;
        }
        self.run[c] = self.run[c].saturating_add(1);
        if !self.counted[c] && (a > 1.0 || self.run[c] >= taper_core::clip::MIN_RUN) {
            self.counted[c] = true;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_watch_counts_runs_and_overs() {
        let mut w = ClipWatch::new(2);
        let feed = |w: &mut ClipWatch, vals: &[f32]| vals.iter().filter(|&&v| w.is_clip(0, v)).count();
        // A lone full-scale peak is not a clip; three in a row is one.
        assert_eq!(feed(&mut w, &[0.5, FULL_SCALE, 0.5]), 0);
        assert_eq!(feed(&mut w, &[FULL_SCALE, -1.0, FULL_SCALE, FULL_SCALE, 0.0]), 1);
        // Anything over full scale is a clip at once, counted once per run.
        assert_eq!(feed(&mut w, &[0.0, 1.2, 1.3, 1.1, 1.4, 0.2]), 1);
        assert_eq!(feed(&mut w, &[1.01, 0.0, -1.01]), 2);
        // Channels are separate.
        assert!(!w.is_clip(1, FULL_SCALE));
    }

    #[test]
    fn rises_at_once_falls_slowly_and_latches_clips() {
        let mut m = Meter::default();
        m.update([1.0, 0.1], [0, 0]);
        assert!((m.level[0] - 0.0).abs() < 1e-4);
        assert!((m.level[1] + 20.0).abs() < 1e-3);
        assert!(!m.clipped());
        // Half a second of silence: down about 5.9 dB, the hold stays.
        m.last -= Duration::from_millis(500);
        m.update([0.0, 0.0], [1, 0]);
        assert!((m.level[0] + 0.5 * FALL_DB_PER_SEC).abs() < 0.2, "{}", m.level[0]);
        assert_eq!(m.hold[0], 0.0);
        assert!(m.clip[0] && !m.clip[1]);
        // The light stays on with no new clips.
        m.update([0.0, 0.0], [1, 0]);
        assert!(m.clipped());
        m.reset();
        assert!(!m.clipped() && m.max[0] == f32::NEG_INFINITY);
        // A new player counts from 0 again; its first clip still lights.
        m.update([0.0, 0.0], [0, 0]);
        assert!(!m.clipped());
        m.update([0.0, 0.0], [1, 0]);
        assert!(m.clipped());
    }
}

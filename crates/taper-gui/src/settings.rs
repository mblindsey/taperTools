//! The Settings window: your own preferences (text size, motion, theme)
//! and the values a new project starts with, kept in `settings.toml` in the
//! settings folder. The theme itself stays in `appearance.toml`
//! ([`crate::theme`]); the window only shows its choices.
//!
//! Opened with the **Settings** button beside Theme, or Cmd+, (Ctrl+, off
//! a Mac). Text size is also changed with Cmd/Ctrl + and − and reset with
//! Cmd/Ctrl 0, anywhere in the app (WCAG 2.2 1.4.4 Resize Text asks for
//! 200%).

use std::path::PathBuf;

use eframe::egui;
use serde::{Deserialize, Serialize};
use taper_core::project::{Arrange, RenderSettings};

use crate::help::HelpExt;

/// Text size, as a share of the standard size: 100% to 200%.
pub const MIN_SCALE: f32 = 1.0;
pub const MAX_SCALE: f32 = 2.0;
/// One press of Cmd/Ctrl + or −.
const STEP: f32 = 0.1;

/// What `settings.toml` holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Text size: 1.0 is 100%.
    pub text_scale: f32,
    /// No sliding or fading when menus and sections open and close.
    pub reduce_motion: bool,
    /// Ask before rendering when the pre-render check found something
    /// (see `precheck.rs`); the findings go to the log either way.
    pub render_popup: bool,
    /// Ask GitHub for a newer TaperBench when it opens, at most once a day
    /// (see `updates.rs`). Off until you turn it on: TaperBench goes online
    /// only when you ask it to.
    pub check_updates: bool,
    /// When the last automatic check was, in seconds since 1970.
    pub last_update_check: u64,
    /// A version whose notice you chose to skip ("0.1.22"); empty for none.
    pub skip_version: String,
    /// What a new project starts with.
    pub new_project: NewProject,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            text_scale: 1.0,
            reduce_motion: false,
            render_popup: true,
            check_updates: false,
            last_update_check: 0,
            skip_version: String::new(),
            new_project: NewProject::default(),
        }
    }
}

/// The Render tab's settings and the Files tab's Recording choice a new
/// project starts with. A project keeps its own once it's made, so a
/// change here never changes a saved project. (A taper profile with its
/// own folder and file names still brings them, as it always has.)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewProject {
    pub render: RenderSettings,
    pub arrange: Arrange,
}

impl PartialEq for NewProject {
    /// The same when they save the same ([`RenderSettings`] has no `==`).
    fn eq(&self, other: &Self) -> bool {
        self.arrange == other.arrange && toml::to_string(&self.render).ok() == toml::to_string(&other.render).ok()
    }
}

/// The settings, where they're kept, and whether the window is open.
#[derive(Debug, Default)]
pub struct Settings {
    pub saved: Saved,
    pub open: bool,
    /// `None` in tests and when there's no settings folder.
    pub(crate) path: Option<PathBuf>,
    /// What was last given to egui: (text size, reduce motion).
    applied: Option<(f32, bool)>,
    /// Where the window was last drawn, for the guide's picture.
    pub(crate) rect: Option<egui::Rect>,
}

impl Settings {
    /// Reads `settings.toml` (the defaults when there's none, or it can't be read).
    pub fn load() -> Settings {
        let path = taper_core::profile::config_dir().ok().map(|d| d.join("settings.toml"));
        let mut saved: Saved = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        saved.text_scale = clamp_scale(saved.text_scale);
        // Where a new project's tracks go is chosen each time, never kept.
        saved.new_project.render.out_dir = None;
        Settings { saved, open: false, path, applied: None, rect: None }
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Ok(text) = toml::to_string(&self.saved) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, text);
        }
    }

    /// Sets the text size (kept between 100% and 200%) and saves it.
    pub fn set_text_scale(&mut self, scale: f32) {
        let scale = clamp_scale(scale);
        if (scale - self.saved.text_scale).abs() > f32::EPSILON {
            self.saved.text_scale = scale;
            self.save();
        }
    }

    /// Once a frame: takes Cmd/Ctrl + − 0 and Cmd/Ctrl+, and gives egui the
    /// text size and motion setting when they change.
    pub fn apply(&mut self, ctx: &egui::Context) {
        let (zoom_in, zoom_out, reset, open) = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut as K, Modifiers as M};
            let cmd = M::COMMAND;
            let zoom_in = i.consume_shortcut(&K::new(cmd, Key::Plus))
                || i.consume_shortcut(&K::new(cmd, Key::Equals))
                || i.consume_shortcut(&K::new(cmd | M::SHIFT, Key::Equals));
            let zoom_out = i.consume_shortcut(&K::new(cmd, Key::Minus));
            let reset = i.consume_shortcut(&K::new(cmd, Key::Num0));
            let open = i.consume_shortcut(&K::new(cmd, Key::Comma));
            (zoom_in, zoom_out, reset, open)
        });
        let s = self.saved.text_scale;
        if zoom_in {
            self.set_text_scale(round(s + STEP));
        } else if zoom_out {
            self.set_text_scale(round(s - STEP));
        } else if reset {
            self.set_text_scale(1.0);
        }
        if open {
            self.open = !self.open;
        }
        let now = (self.saved.text_scale, self.saved.reduce_motion);
        if self.applied != Some(now) {
            // TaperBench does its own zoom keys, kept between 100% and 200%
            // and saved; egui's own would go anywhere and be forgotten.
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            ctx.set_zoom_factor(now.0);
            let time = if now.1 { 0.0 } else { egui::Style::default().animation_time };
            ctx.all_styles_mut(|s| s.animation_time = time);
            self.applied = Some(now);
        }
    }

    /// The Settings window. `current` is the open project's Render settings
    /// and Recording choice, for "Use this project's settings"; `updates`
    /// is for Check now and what the last check found.
    pub fn window(
        &mut self,
        ctx: &egui::Context,
        appearance: &mut crate::theme::Appearance,
        updates: &mut crate::updates::Updates,
        current: impl FnOnce() -> NewProject,
    ) {
        if !self.open {
            return;
        }
        let mut open = self.open;
        let mut changed = false;
        let mut take_current = false;
        let mut reset_new = false;
        let shown = egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            // As tall as it needs, up to the app window's height; at large
            // text sizes the rest scrolls.
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 60.0))
            .show(ctx, |ui| {
                let tallest = (ui.ctx().content_rect().height() - 120.0).max(200.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .min_scrolled_height(tallest)
                    .max_height(tallest)
                    .show(ui, |ui| {
                        crate::help::section(ui, "App", "settings.app");
                        egui::Grid::new("settings-app").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                            let l = ui.label("Text size").help("settings.text_size");
                            ui.horizontal(|ui| {
                                let mut pct = (self.saved.text_scale * 100.0).round();
                                let r = ui
                                    .add(
                                        egui::Slider::new(&mut pct, MIN_SCALE * 100.0..=MAX_SCALE * 100.0)
                                            .step_by(10.0)
                                            .fixed_decimals(0)
                                            .suffix("%"),
                                    )
                                    .labelled_by(l.id)
                                    .help("settings.text_size");
                                // Applied when the slider is let go, so the
                                // window doesn't grow under the pointer.
                                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                                    self.set_text_scale(pct / 100.0);
                                }
                                if ui.button("Reset").help("settings.text_size").clicked() {
                                    self.set_text_scale(1.0);
                                }
                            });
                            ui.end_row();
                            let l = ui.label("Theme").help("app.theme");
                            let mut picked = None;
                            egui::ComboBox::from_id_salt("settings-theme")
                                .selected_text(appearance.choice.label())
                                .show_ui(ui, |ui| {
                                    for c in
                                        crate::theme::Choice::STANDARD.into_iter().chain(crate::theme::Choice::RETRO)
                                    {
                                        if ui.selectable_label(appearance.choice == c, c.label()).clicked() {
                                            picked = Some(c);
                                        }
                                    }
                                })
                                .response
                                .labelled_by(l.id)
                                .help("app.theme");
                            if let Some(c) = picked {
                                appearance.set(c);
                            }
                            ui.end_row();
                            ui.label("");
                            changed |= ui
                                .checkbox(&mut self.saved.reduce_motion, "Reduce motion")
                                .help("settings.reduce_motion")
                                .changed();
                            ui.end_row();
                            ui.label("");
                            changed |= ui
                                .checkbox(
                                    &mut self.saved.render_popup,
                                    "Ask before rendering when the check finds something",
                                )
                                .help("settings.render_popup")
                                .changed();
                            ui.end_row();
                            ui.label("");
                            let turned = ui
                                .checkbox(&mut self.saved.check_updates, "Check for updates automatically")
                                .help("settings.check_updates")
                                .changed();
                            ui.end_row();
                            ui.label("");
                            ui.horizontal_wrapped(|ui| {
                                let r = ui
                                    .add_enabled(!updates.checking(), egui::Button::new("Check now"))
                                    .help("settings.check_now");
                                // Turning it on checks at once, as Check now does.
                                if r.clicked() || (turned && self.saved.check_updates) {
                                    updates.start(ui.ctx(), true);
                                }
                                ui.weak(updates.status());
                            });
                            ui.end_row();
                            changed |= turned;
                        });
                        ui.weak(
                            "Cmd + and Cmd − change the text size anywhere, and Cmd 0 sets it back (Ctrl off a Mac).",
                        );

                        ui.separator();
                        crate::help::section(ui, "New projects", "settings.new_projects");
                        ui.label(
                            "What the Render tab and the Files tab's Recording choice start with when TaperBench \
                         opens. A project you open keeps its own.",
                        );
                        egui::Grid::new("settings-new").num_columns(2).spacing([12.0, 4.0]).striped(true).show(
                            ui,
                            |ui| {
                                for (k, v) in summary(&self.saved.new_project) {
                                    ui.label(k);
                                    ui.label(v);
                                    ui.end_row();
                                }
                            },
                        );
                        ui.horizontal_wrapped(|ui| {
                            take_current |=
                                ui.button("Use this project's settings").help("settings.use_current").clicked();
                            reset_new |= ui.button("TaperBench's own").help("settings.new_projects").clicked();
                        });
                    });
            });
        self.rect = shown.map(|s| s.response.rect);
        if take_current {
            self.saved.new_project = current();
            self.saved.new_project.render.out_dir = None;
            changed = true;
        }
        if reset_new {
            self.saved.new_project = NewProject::default();
            changed = true;
        }
        if changed {
            self.save();
        }
        // Escape closes it, as it does About.
        if !open || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            open = false;
        }
        self.open = open;
    }
}

fn clamp_scale(s: f32) -> f32 {
    if s.is_finite() {
        s.clamp(MIN_SCALE, MAX_SCALE)
    } else {
        1.0
    }
}

/// To the nearest 10%, so repeated presses land on round sizes.
fn round(s: f32) -> f32 {
    (s * 10.0).round() / 10.0
}

/// The new-project settings as (name, value) lines for the window.
pub fn summary(n: &NewProject) -> Vec<(&'static str, String)> {
    let r = &n.render;
    let fmt = r.output_format();
    let mut quality = match fmt {
        taper_core::OutputFormat::Flac => format!("level {}", r.flac_level),
        taper_core::OutputFormat::Mp3 => r.mp3.clone(),
        taper_core::OutputFormat::Ogg => format!("quality {}", r.vorbis_quality),
        taper_core::OutputFormat::Opus => format!("{} kbps", r.opus_kbps),
        taper_core::OutputFormat::Aac => format!("{} kbps", r.aac_kbps),
        _ => String::new(),
    };
    if !quality.is_empty() {
        quality = format!(", {quality}");
    }
    let rate = if r.rate.trim().is_empty() { "same".to_string() } else { format!("{} Hz", r.rate.trim()) };
    let extras: Vec<&str> = [
        (r.tags, "tags"),
        (r.ffp, ".ffp"),
        (r.md5, ".md5"),
        (r.info, "info file"),
        (r.cue, "cue sheet"),
        (r.save_project, "project"),
    ]
    .into_iter()
    .filter_map(|(on, s)| on.then_some(s))
    .collect();
    let arrange = match n.arrange {
        Arrange::Auto => "join the recorder's split parts",
        Arrange::OneTrack => "all files on one track",
        Arrange::Separate => "each file its own track",
    };
    vec![
        ("Format", format!("{}{quality}", fmt.label())),
        ("Bit depth", crate::render_tab::bits_label(&r.bits)),
        ("Sample rate", rate),
        ("Dither", r.dither.name().to_string()),
        ("Folder name", r.naming.folder_names.clone()),
        ("File names", r.naming.file_names.clone()),
        (
            "Save in",
            r.save_in.as_ref().map_or_else(|| "next to the recording".to_string(), |p| p.display().to_string()),
        ),
        ("Also write", if extras.is_empty() { "nothing else".into() } else { extras.join(", ") }),
        ("Recording", arrange.to_string()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_size_stays_between_100_and_200_percent_and_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut s = Settings { path: Some(path.clone()), ..Default::default() };
        s.saved.text_scale = 1.0;
        s.set_text_scale(3.0);
        assert_eq!(s.saved.text_scale, MAX_SCALE);
        s.set_text_scale(0.5);
        assert_eq!(s.saved.text_scale, MIN_SCALE);
        s.set_text_scale(1.5);
        let back: Saved = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.text_scale, 1.5);
        // An empty or older file is 100%, with TaperBench's own new-project values.
        let empty: Saved = toml::from_str("").unwrap();
        assert_eq!(empty, Saved::default());
        assert_eq!(clamp_scale(f32::NAN), 1.0);
    }

    #[test]
    fn new_project_settings_round_trip() {
        let mut n = NewProject::default();
        n.render.format = "wv".into();
        n.render.bits = "16".into();
        n.render.md5 = true;
        n.arrange = Arrange::Separate;
        let saved = Saved { new_project: n.clone(), ..Default::default() };
        let back: Saved = toml::from_str(&toml::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back.new_project.arrange, Arrange::Separate);
        assert_eq!(back.new_project.render.bits, "16");
        assert!(back.new_project.render.md5);
        let lines = summary(&back.new_project);
        assert!(lines.iter().any(|(k, v)| *k == "Bit depth" && v == "16-bit"), "{lines:?}");
        assert!(lines.iter().any(|(k, v)| *k == "Recording" && v == "each file its own track"));
    }
}

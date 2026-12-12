//! Light and dark mode, and the retro themes.
//!
//! The Theme setting (the button beside Help in the tab bar) is System,
//! Light, Dark or one of the retro themes ([`retro`]), kept in
//! `appearance.toml` in the settings folder. System,
//! the default, follows the computer's own setting and switches with it
//! while the app is open:
//! - macOS and Windows: eframe reads the system theme and is told when it
//!   changes;
//! - Linux: winit can't see it, so a background thread asks the desktop
//!   portal (`org.freedesktop.appearance` `color-scheme`, which GNOME, KDE
//!   and most other desktops answer) every couple of seconds. With no
//!   portal, or no preference set there, the app is dark.
//!
//! The editor's waveform lanes and the mixer dock paint themselves in the
//! [`desk`] colours: dark in both standard themes, like a mixing desk, and
//! the retro theme's own colours otherwise, with clip red always the same.
//! The colours of text on the window's own background (warnings, errors)
//! come from [`warn`] and [`error`] so they stay readable on light and dark
//! backgrounds alike.
//!
//! Light and Dark meet WCAG 2.2 AA ([`standard`]: text and hints at 4.5:1,
//! control edges and the keyboard focus ring at 3:1; [`focus_ring`] draws
//! the ring). High contrast ([`high_contrast`]) goes further: every text
//! colour at 7:1 (AAA), 2-pixel control edges and a 3-pixel focus ring.
//! The retro themes are for fun and aren't held to either.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use std::cell::Cell;

use eframe::egui::{self, Color32, CornerRadius, Stroke, Theme, ThemePreference};
use serde::{Deserialize, Serialize};

/// What the user picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Choice {
    /// Follow the computer's light or dark setting.
    #[default]
    System,
    Light,
    Dark,
    /// White and yellow on black, with heavy edges (WCAG AAA text contrast).
    HighContrast,
    // Retro themes: original looks after an era of gear or screens.
    /// A late-70s silver cassette deck.
    SilverDeck,
    /// A 60s/70s broadcast desk and reel-to-reel.
    StudioConsole,
    /// A DAT or MiniDisc recorder's display.
    DeckLcd,
    /// A late-90s desktop media player.
    MediaPlayer,
    /// A green-screen terminal.
    Phosphor,
}

impl Choice {
    /// The standard themes, then the retro ones (the menu's two groups).
    pub const STANDARD: [Choice; 4] = [Choice::System, Choice::Light, Choice::Dark, Choice::HighContrast];
    pub const RETRO: [Choice; 5] =
        [Choice::SilverDeck, Choice::StudioConsole, Choice::DeckLcd, Choice::MediaPlayer, Choice::Phosphor];

    pub fn label(self) -> &'static str {
        match self {
            Choice::System => "Match system",
            Choice::Light => "Light",
            Choice::Dark => "Dark",
            Choice::HighContrast => "High contrast",
            Choice::SilverDeck => "Brushed Silver Deck",
            Choice::StudioConsole => "Studio Console",
            Choice::DeckLcd => "Digital Deck LCD",
            Choice::MediaPlayer => "Late-90s Media Player",
            Choice::Phosphor => "Phosphor Green",
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    theme: Choice,
}

/// The theme setting, where it's kept, and (on Linux) what the desktop says.
#[derive(Debug, Default)]
pub struct Appearance {
    pub choice: Choice,
    /// `None` in tests and when there's no settings folder.
    pub(crate) path: Option<PathBuf>,
    /// The desktop's light/dark preference where eframe can't see it
    /// (Linux), from [`watch_system`]: see [`NONE`], [`LIGHT`], [`DARK`].
    system: Option<Arc<AtomicU8>>,
    /// What was last given to egui, so it's only set when it changes.
    applied: Option<(Choice, ThemePreference)>,
}

/// Values of the Linux watcher's shared byte.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const NONE: u8 = 0;
pub const LIGHT: u8 = 1;
pub const DARK: u8 = 2;

impl Appearance {
    /// Reads `appearance.toml` (System when there's none, or it can't be read).
    pub fn load() -> Appearance {
        let path = taper_core::profile::config_dir().ok().map(|d| d.join("appearance.toml"));
        let saved: Saved = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        Appearance { choice: saved.theme, path, system: None, applied: None }
    }

    /// Starts following the desktop's setting where eframe can't (Linux).
    pub fn watch_system(&mut self, ctx: &egui::Context) {
        self.system = watch_system(ctx);
    }

    /// Changes the setting and saves it.
    pub fn set(&mut self, choice: Choice) {
        if choice == self.choice {
            return;
        }
        self.choice = choice;
        let Some(path) = &self.path else { return };
        if let Ok(text) = toml::to_string(&Saved { theme: choice }) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, text);
        }
    }

    /// What egui should use now.
    pub fn preference(&self) -> ThemePreference {
        if let Some(r) = retro(self.choice) {
            return if r.look.dark { ThemePreference::Dark } else { ThemePreference::Light };
        }
        match self.choice {
            Choice::Light => ThemePreference::Light,
            Choice::Dark | Choice::HighContrast => ThemePreference::Dark,
            _ => match self.system.as_ref().map(|s| s.load(Ordering::Relaxed)) {
                Some(LIGHT) => ThemePreference::Light,
                Some(DARK) => ThemePreference::Dark,
                // eframe's own idea of the system theme (macOS, Windows),
                // or dark when it has none.
                _ => ThemePreference::System,
            },
        }
    }

    /// Gives egui the theme, and the editor and mixer their colours
    /// ([`desk`]), once a frame (cheap when nothing changed).
    pub fn apply(&mut self, ctx: &egui::Context) {
        let pref = self.preference();
        let now = (self.choice, pref);
        if self.applied != Some(now) {
            match retro(self.choice) {
                Some(r) => {
                    let base = if r.look.dark { Theme::Dark } else { Theme::Light };
                    ctx.set_visuals_of(base, r.look.visuals());
                }
                None if self.choice == Choice::HighContrast => {
                    ctx.set_visuals_of(Theme::Dark, high_contrast());
                    ctx.set_visuals_of(Theme::Light, high_contrast());
                }
                None => {
                    ctx.set_visuals_of(Theme::Dark, standard(true));
                    ctx.set_visuals_of(Theme::Light, standard(false));
                }
            }
            ctx.set_theme(pref);
            self.applied = Some(now);
        }
        DESK.with(|d| d.set(retro(self.choice).map_or(STANDARD_DESK, |r| r.desk)));
        HIGH.with(|h| h.set(self.choice == Choice::HighContrast));
    }

    /// The Theme button: a menu of System, Light and Dark.
    pub fn button(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let mut picked = None;
        let r = ui
            .menu_button("Theme", |ui| {
                for c in Choice::STANDARD {
                    if ui.radio(self.choice == c, c.label()).clicked() {
                        picked = Some(c);
                        ui.close();
                    }
                }
                ui.separator();
                ui.weak("Retro, for fun (contrast not checked)");
                for c in Choice::RETRO {
                    if ui.radio(self.choice == c, c.label()).clicked() {
                        picked = Some(c);
                        ui.close();
                    }
                }
            })
            .response;
        if let Some(c) = picked {
            self.set(c);
            self.apply(ui.ctx());
        }
        r
    }
}

/// The standard Dark or Light look: egui's own, with the changes WCAG 2.2
/// level AA asks for (see the guide's Accessibility page):
/// - text, hints and links at 4.5:1 or more against the panels
///   (1.4.3 Contrast (Minimum)); egui's own hint text is about 2.7:1;
/// - the edges of buttons, checkboxes and text boxes at 3:1 or more
///   against the panels, so a control can be seen as one (1.4.11 Non-text
///   Contrast);
/// - a 2-pixel edge on the control that has the keyboard focus (2.4.7
///   Focus Visible; [`focus_ring`] draws the ring around it).
///
/// `standard_meets_aa` in the tests measures every pair.
pub fn standard(dark: bool) -> egui::Visuals {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let (text, weak, edge, link) = if dark {
        (Color32::from_gray(190), Color32::from_gray(150), Color32::from_gray(125), Color32::from_rgb(110, 180, 255))
    } else {
        (Color32::from_gray(45), Color32::from_gray(95), Color32::from_gray(118), Color32::from_rgb(0, 90, 170))
    };
    v.widgets.noninteractive.fg_stroke.color = text;
    v.weak_text_color = Some(weak);
    v.hyperlink_color = link;
    v.warn_fg_color = warn_for(dark);
    v.error_fg_color = error_for(dark);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, edge);
    v.widgets.active.bg_stroke.width = 2.0;
    v
}

/// The High contrast look: white text and yellow highlights on black, for
/// people who need more than AA (WCAG 2.2 level AAA for text, 1.4.6
/// Contrast (Enhanced)):
/// - every text colour (text, hints, links, warnings, errors, selected
///   text) at 7:1 or more against what's behind it;
/// - 2-pixel edges on every button, tick box and text box, in light grey;
/// - a 3-pixel focus ring in yellow ([`focus_ring`]);
/// - the selection (the tab you're on, the main buttons) black on yellow.
///
/// `high_contrast_meets_aaa` in the tests measures every pair.
pub fn high_contrast() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    let (black, white, field, edge) = (Color32::BLACK, Color32::WHITE, Color32::from_gray(18), Color32::from_gray(200));
    let yellow = Color32::from_rgb(255, 230, 0);
    v.panel_fill = black;
    v.window_fill = black;
    v.extreme_bg_color = field;
    v.text_edit_bg_color = Some(field);
    v.faint_bg_color = Color32::from_gray(24);
    v.code.bg_color = Color32::from_gray(24);
    v.override_text_color = None;
    v.weak_text_color = Some(Color32::from_gray(215));
    v.hyperlink_color = Color32::from_rgb(120, 210, 255);
    v.warn_fg_color = Color32::from_rgb(255, 200, 60);
    v.error_fg_color = Color32::from_rgb(255, 130, 130);
    v.selection.bg_fill = yellow;
    v.selection.stroke = Stroke::new(2.0, black);
    v.window_stroke = Stroke::new(2.0, white);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = black;
    w.noninteractive.weak_bg_fill = black;
    w.noninteractive.fg_stroke = Stroke::new(1.0, white);
    w.noninteractive.bg_stroke = Stroke::new(1.0, edge);
    for (wv, fill) in [
        (&mut w.inactive, Color32::from_gray(20)),
        (&mut w.hovered, Color32::from_gray(50)),
        (&mut w.active, Color32::from_gray(70)),
        (&mut w.open, Color32::from_gray(50)),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.fg_stroke = Stroke::new(1.5, white);
        wv.expansion = 0.0;
    }
    w.inactive.bg_stroke = Stroke::new(2.0, edge);
    w.hovered.bg_stroke = Stroke::new(2.0, yellow);
    w.active.bg_stroke = Stroke::new(3.0, yellow);
    w.open.bg_stroke = Stroke::new(2.0, yellow);
    v
}

thread_local! {
    /// High contrast is in use (for the focus ring's width), set by
    /// [`Appearance::apply`].
    static HIGH: Cell<bool> = const { Cell::new(false) };
}

/// The colour of the keyboard focus ring: the selection's text colour,
/// which stands out against the panels in either standard theme.
fn focus_color(v: &egui::Visuals) -> Color32 {
    if HIGH.with(Cell::get) {
        return v.selection.bg_fill;
    }
    v.override_text_color.unwrap_or(v.selection.stroke.color)
}

/// The focus ring's width: 2 pixels, 3 in High contrast.
fn focus_width() -> f32 {
    if HIGH.with(Cell::get) {
        3.0
    } else {
        2.0
    }
}

/// Draws a 2-pixel ring around the control that has the keyboard focus,
/// above everything else, so someone moving through the window with Tab
/// can always see where they are (WCAG 2.4.7 Focus Visible). Called once a
/// frame after the window is drawn. A text box being typed in has its own
/// edge and gets no ring.
pub fn focus_ring(ctx: &egui::Context) {
    let Some(id) = ctx.memory(|m| m.focused()) else { return };
    let Some(r) = ctx.read_response(id) else { return };
    if !r.visible() || ctx.text_edit_focused() {
        return;
    }
    let color = focus_color(&ctx.global_style().visuals);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    painter.with_clip_rect(r.interact_rect.expand(4.0)).rect_stroke(
        r.rect.expand(2.0),
        CornerRadius::same(6),
        Stroke::new(focus_width(), color),
        egui::StrokeKind::Outside,
    );
}

/// Draws the rest of `ui` in the dark theme when the window is in the
/// standard Light theme: for the editor's lanes and the mixer, which paint
/// their own dark backgrounds. (A retro theme paints them in its own
/// colours, which go with its widgets.)
pub fn dark_inside(ui: &mut egui::Ui) {
    if desk().standard && !ui.visuals().dark_mode {
        let dark = ui.ctx().style_of(egui::Theme::Dark).visuals.clone();
        *ui.visuals_mut() = dark;
    }
}

// ---------------------------------------------------------------- desk

/// The colours the editor's lanes, waveform, meters and mixer are painted
/// in. They draw themselves rather than taking egui's widget colours, so
/// each theme gives them a set of its own. Clip red ([`CLIP_RED`]) is the
/// same in every theme, so a clip always looks like a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Desk {
    /// The standard set (Light and Dark).
    pub standard: bool,
    /// What [`Desk::gray`] 0 and 255 become: the painted surfaces' greys
    /// are shades between these two (black and white in the standard set).
    pub lo: Color32,
    pub hi: Color32,
    pub wave: Color32,
    /// The whole show's waveform in the overview strip.
    pub overview: Color32,
    pub playhead: Color32,
    pub mark: Color32,
    pub selected: Color32,
    pub suggest: Color32,
    pub trim: Color32,
    pub fade: Color32,
    /// The on state of FX, power and the master.
    pub accent: Color32,
    /// Meter segments: up to -18 dB, -18 to -6 dB, -6 to 0 dB.
    pub meter_low: Color32,
    pub meter_mid: Color32,
    pub meter_high: Color32,
}

/// Clip and over indicators: the same red in every theme.
pub const CLIP_RED: Color32 = Color32::from_rgb(230, 50, 50);

impl Desk {
    /// The painted grey `n` (0 = darkest surface, 255 = brightest text) in
    /// this theme's colours. In the standard set it's `Color32::from_gray(n)`.
    pub fn gray(&self, n: u8) -> Color32 {
        let mix = |lo: u8, hi: u8| {
            let (lo, hi, n) = (u32::from(lo), u32::from(hi), u32::from(n));
            ((lo * (255 - n) + hi * n + 127) / 255) as u8
        };
        Color32::from_rgb(mix(self.lo.r(), self.hi.r()), mix(self.lo.g(), self.hi.g()), mix(self.lo.b(), self.hi.b()))
    }

    /// Whether the painted surfaces are light (dark text on them).
    pub fn is_light(&self) -> bool {
        let lum = |c: Color32| 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
        lum(self.lo) > lum(self.hi)
    }

    /// A painted grey given as a colour (its red channel), as [`Desk::gray`].
    pub fn tint(&self, gray: Color32) -> Color32 {
        self.gray(gray.r())
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const STANDARD_DESK: Desk = Desk {
    standard: true,
    lo: Color32::BLACK,
    hi: Color32::WHITE,
    wave: rgb(70, 150, 230),
    overview: rgb(60, 100, 150),
    playhead: rgb(90, 220, 120),
    mark: rgb(240, 150, 40),
    selected: rgb(255, 220, 60),
    suggest: rgb(80, 220, 230),
    trim: rgb(215, 215, 225),
    fade: rgb(240, 225, 140),
    accent: rgb(64, 190, 170),
    meter_low: rgb(60, 180, 90),
    meter_mid: rgb(220, 200, 60),
    meter_high: rgb(235, 130, 40),
};

thread_local! {
    /// This frame's desk colours, set by [`Appearance::apply`]. (Per thread:
    /// the app draws on one, and each GUI test runs on its own.)
    static DESK: Cell<Desk> = const { Cell::new(STANDARD_DESK) };
}

/// The editor's and mixer's colours for the theme in use.
pub fn desk() -> Desk {
    DESK.with(Cell::get)
}

// ---------------------------------------------------------------- retro

/// The window's colours in a retro theme, built on egui's light or dark
/// look.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub dark: bool,
    /// Panels (the window's background) and windows / menus.
    pub panel: Color32,
    pub window: Color32,
    /// Text boxes and other sunken fields.
    pub field: Color32,
    /// Stripes and faint backgrounds.
    pub faint: Color32,
    /// Buttons: at rest, under the pointer, pressed.
    pub button: Color32,
    pub hover: Color32,
    pub press: Color32,
    /// Button and frame edges.
    pub edge: Color32,
    pub text: Color32,
    pub selection: Color32,
    pub link: Color32,
    pub radius: u8,
}

impl Look {
    pub fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        let r = CornerRadius::same(self.radius);
        v.panel_fill = self.panel;
        v.window_fill = self.window;
        v.extreme_bg_color = self.field;
        v.text_edit_bg_color = Some(self.field);
        v.faint_bg_color = self.faint;
        v.code.bg_color = self.faint;
        v.hyperlink_color = self.link;
        v.override_text_color = Some(self.text);
        v.selection.bg_fill = self.selection;
        v.selection.stroke = Stroke::new(1.0, self.text);
        v.window_stroke = Stroke::new(1.0, self.edge);
        v.window_corner_radius = CornerRadius::same(self.radius.saturating_add(2));
        v.menu_corner_radius = r;
        v.warn_fg_color = warn_for(self.dark);
        v.error_fg_color = error_for(self.dark);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = self.panel;
        w.noninteractive.weak_bg_fill = self.panel;
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.edge.gamma_multiply(0.6));
        w.noninteractive.fg_stroke.color = self.text;
        for (wv, fill) in [
            (&mut w.inactive, self.button),
            (&mut w.hovered, self.hover),
            (&mut w.active, self.press),
            (&mut w.open, self.press),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.fg_stroke.color = self.text;
            wv.corner_radius = r;
        }
        w.noninteractive.corner_radius = r;
        w.inactive.bg_stroke = Stroke::new(1.0, self.edge);
        w.hovered.bg_stroke = Stroke::new(1.0, self.text.gamma_multiply(0.7));
        w.active.bg_stroke = Stroke::new(1.0, self.text);
        v
    }
}

/// A retro theme: the window's look and the desk's colours.
#[derive(Clone, Copy, Debug)]
pub struct Retro {
    pub look: Look,
    pub desk: Desk,
}

pub fn retro(c: Choice) -> Option<Retro> {
    Some(match c {
        Choice::System | Choice::Light | Choice::Dark | Choice::HighContrast => return None,
        // Light aluminium panels, black legends, amber meter needles.
        Choice::SilverDeck => Retro {
            look: Look {
                dark: false,
                panel: rgb(214, 216, 220),
                window: rgb(226, 228, 232),
                field: rgb(244, 245, 247),
                faint: rgb(204, 207, 212),
                button: rgb(194, 197, 203),
                hover: rgb(180, 184, 191),
                press: rgb(162, 167, 175),
                edge: rgb(118, 122, 130),
                text: rgb(22, 24, 28),
                selection: rgb(232, 170, 70),
                link: rgb(30, 70, 150),
                radius: 2,
            },
            desk: Desk {
                standard: false,
                lo: rgb(236, 237, 240),
                hi: rgb(16, 18, 22),
                wave: rgb(52, 84, 140),
                overview: rgb(110, 135, 180),
                playhead: rgb(20, 120, 60),
                mark: rgb(200, 110, 0),
                selected: rgb(170, 120, 0),
                suggest: rgb(0, 125, 150),
                trim: rgb(60, 62, 70),
                fade: rgb(150, 110, 20),
                accent: rgb(205, 130, 20),
                meter_low: rgb(60, 150, 70),
                meter_mid: rgb(210, 170, 30),
                meter_high: rgb(225, 110, 30),
            },
        },
        // Cream and putty panels, dark green controls, a light-blue reel.
        Choice::StudioConsole => Retro {
            look: Look {
                dark: false,
                panel: rgb(232, 225, 205),
                window: rgb(240, 234, 216),
                field: rgb(250, 246, 234),
                faint: rgb(222, 214, 192),
                button: rgb(212, 203, 178),
                hover: rgb(198, 188, 160),
                press: rgb(182, 171, 142),
                edge: rgb(110, 100, 80),
                text: rgb(34, 32, 26),
                selection: rgb(150, 196, 170),
                link: rgb(30, 90, 140),
                radius: 3,
            },
            desk: Desk {
                standard: false,
                lo: rgb(240, 234, 216),
                hi: rgb(30, 28, 24),
                wave: rgb(30, 95, 72),
                overview: rgb(90, 140, 120),
                playhead: rgb(30, 110, 190),
                mark: rgb(195, 100, 20),
                selected: rgb(180, 130, 0),
                suggest: rgb(60, 140, 190),
                trim: rgb(70, 60, 50),
                fade: rgb(150, 100, 30),
                accent: rgb(40, 115, 82),
                meter_low: rgb(50, 140, 70),
                meter_mid: rgb(200, 160, 30),
                meter_high: rgb(210, 100, 30),
            },
        },
        // A charcoal body, grey-green LCD text and orange LEDs.
        Choice::DeckLcd => Retro {
            look: Look {
                dark: true,
                panel: rgb(30, 32, 32),
                window: rgb(38, 40, 40),
                field: rgb(18, 24, 18),
                faint: rgb(40, 44, 42),
                button: rgb(52, 56, 56),
                hover: rgb(66, 70, 70),
                press: rgb(82, 88, 86),
                edge: rgb(86, 94, 86),
                text: rgb(182, 198, 164),
                selection: rgb(84, 104, 58),
                link: rgb(240, 150, 60),
                radius: 2,
            },
            desk: Desk {
                standard: false,
                lo: rgb(10, 16, 10),
                hi: rgb(196, 212, 176),
                wave: rgb(160, 196, 110),
                overview: rgb(110, 140, 80),
                playhead: rgb(245, 145, 45),
                mark: rgb(245, 145, 45),
                selected: rgb(255, 200, 90),
                suggest: rgb(120, 200, 200),
                trim: rgb(200, 212, 186),
                fade: rgb(220, 200, 110),
                accent: rgb(245, 145, 45),
                meter_low: rgb(140, 190, 90),
                meter_mid: rgb(210, 200, 80),
                meter_high: rgb(245, 145, 45),
            },
        },
        // Gunmetal panels, square bevelled buttons, bright green readouts.
        Choice::MediaPlayer => Retro {
            look: Look {
                dark: true,
                panel: rgb(44, 48, 56),
                window: rgb(52, 56, 66),
                field: rgb(8, 10, 12),
                faint: rgb(52, 57, 66),
                button: rgb(70, 76, 88),
                hover: rgb(86, 92, 106),
                press: rgb(58, 62, 72),
                edge: rgb(120, 128, 142),
                text: rgb(212, 222, 230),
                selection: rgb(36, 120, 60),
                link: rgb(90, 200, 255),
                radius: 0,
            },
            desk: Desk {
                standard: false,
                lo: rgb(6, 8, 10),
                hi: rgb(205, 220, 230),
                wave: rgb(60, 230, 90),
                overview: rgb(40, 150, 60),
                playhead: rgb(250, 250, 120),
                mark: rgb(255, 170, 40),
                selected: rgb(255, 240, 80),
                suggest: rgb(90, 200, 255),
                trim: rgb(200, 210, 220),
                fade: rgb(230, 220, 120),
                accent: rgb(60, 230, 90),
                meter_low: rgb(40, 220, 70),
                meter_mid: rgb(230, 220, 40),
                meter_high: rgb(255, 140, 30),
            },
        },
        // Green on black, every grey a shade of phosphor.
        Choice::Phosphor => Retro {
            look: Look {
                dark: true,
                panel: rgb(4, 10, 5),
                window: rgb(6, 16, 8),
                field: rgb(0, 0, 0),
                faint: rgb(8, 22, 11),
                button: rgb(10, 36, 16),
                hover: rgb(16, 58, 26),
                press: rgb(24, 82, 36),
                edge: rgb(30, 120, 50),
                text: rgb(80, 255, 110),
                selection: rgb(20, 96, 40),
                link: rgb(170, 255, 180),
                radius: 0,
            },
            desk: Desk {
                standard: false,
                lo: rgb(0, 0, 0),
                hi: rgb(90, 255, 120),
                wave: rgb(60, 220, 90),
                overview: rgb(30, 130, 50),
                playhead: rgb(210, 255, 210),
                mark: rgb(220, 255, 120),
                selected: rgb(255, 255, 190),
                suggest: rgb(0, 200, 170),
                trim: rgb(140, 230, 150),
                fade: rgb(180, 240, 120),
                accent: rgb(90, 255, 120),
                meter_low: rgb(40, 190, 70),
                meter_mid: rgb(150, 235, 80),
                meter_high: rgb(225, 255, 130),
            },
        },
    })
}

/// A warning's text colour (orange), readable on the window's background.
pub fn warn(ui: &egui::Ui) -> Color32 {
    if HIGH.with(Cell::get) {
        return ui.visuals().warn_fg_color;
    }
    warn_for(ui.visuals().dark_mode)
}

fn warn_for(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(220, 150, 60)
    } else {
        Color32::from_rgb(170, 95, 0)
    }
}

/// A pass's text colour (green), readable on the window's background.
pub fn ok(ui: &egui::Ui) -> Color32 {
    if HIGH.with(Cell::get) {
        HIGH_OK
    } else if ui.visuals().dark_mode {
        Color32::from_rgb(110, 200, 110)
    } else {
        Color32::from_rgb(20, 130, 40)
    }
}

/// An error's text colour (red), readable on the window's background.
pub fn error(ui: &egui::Ui) -> Color32 {
    if HIGH.with(Cell::get) {
        return ui.visuals().error_fg_color;
    }
    error_for(ui.visuals().dark_mode)
}

/// A pass's colour in High contrast.
const HIGH_OK: Color32 = Color32::from_rgb(120, 235, 120);

fn error_for(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(230, 100, 90)
    } else {
        Color32::from_rgb(190, 30, 30)
    }
}

/// Which theme a `color-scheme` value from the desktop portal means:
/// 1 prefers dark, 2 prefers light, anything else has no preference.
/// (Only Linux asks the portal; the tests check it everywhere.)
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn from_portal(value: u32) -> u8 {
    match value {
        1 => DARK,
        2 => LIGHT,
        _ => NONE,
    }
}

#[cfg(target_os = "linux")]
fn watch_system(ctx: &egui::Context) -> Option<Arc<AtomicU8>> {
    use std::time::Duration;
    let state = Arc::new(AtomicU8::new(NONE));
    // The first answer before the window opens, so it doesn't flash dark.
    let first = linux::read();
    state.store(first.unwrap_or(NONE), Ordering::Relaxed);
    if first.is_none() && linux::read().is_none() {
        // No portal at all: nothing to follow.
        return None;
    }
    let shared = state.clone();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("theme-watch".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        let now = linux::read().unwrap_or(NONE);
        if shared.swap(now, Ordering::Relaxed) != now {
            ctx.request_repaint();
        }
    });
    Some(state)
}

#[cfg(not(target_os = "linux"))]
fn watch_system(_ctx: &egui::Context) -> Option<Arc<AtomicU8>> {
    // eframe follows the system theme itself.
    None
}

#[cfg(target_os = "linux")]
mod linux {
    use std::time::Duration;

    use dbus::arg::{RefArg, Variant};
    use dbus::blocking::Connection;

    const DEST: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const IFACE: &str = "org.freedesktop.portal.Settings";
    const NS: &str = "org.freedesktop.appearance";
    const KEY: &str = "color-scheme";

    /// The desktop's preference ([`super::NONE`], `LIGHT` or `DARK`), or
    /// `None` when there's no session bus or portal to ask.
    pub fn read() -> Option<u8> {
        let conn = Connection::new_session().ok()?;
        let proxy = conn.with_proxy(DEST, PATH, Duration::from_millis(500));
        // ReadOne (portal version 2 and later), else the older Read, which
        // wraps the value in a second variant.
        let value: Option<Variant<Box<dyn RefArg>>> = proxy
            .method_call(IFACE, "ReadOne", (NS, KEY))
            .or_else(|_| proxy.method_call(IFACE, "Read", (NS, KEY)))
            .ok()
            .map(|(v,): (Variant<Box<dyn RefArg>>,)| v);
        Some(super::from_portal(number(&value?.0).unwrap_or(0)))
    }

    /// The number inside however many variants wrap it.
    fn number(a: &dyn RefArg) -> Option<u32> {
        if let Some(n) = a.as_u64() {
            return u32::try_from(n).ok();
        }
        number(a.as_iter()?.next()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_values() {
        assert_eq!(from_portal(0), NONE);
        assert_eq!(from_portal(1), DARK);
        assert_eq!(from_portal(2), LIGHT);
        assert_eq!(from_portal(7), NONE);
    }

    #[test]
    fn preference_follows_choice_and_desktop() {
        let mut a = Appearance::default();
        assert_eq!(a.preference(), ThemePreference::System);
        let desk = Arc::new(AtomicU8::new(LIGHT));
        a.system = Some(desk.clone());
        assert_eq!(a.preference(), ThemePreference::Light);
        desk.store(DARK, Ordering::Relaxed);
        assert_eq!(a.preference(), ThemePreference::Dark);
        desk.store(NONE, Ordering::Relaxed);
        assert_eq!(a.preference(), ThemePreference::System);
        a.set(Choice::Light);
        desk.store(DARK, Ordering::Relaxed);
        assert_eq!(a.preference(), ThemePreference::Light);
        a.set(Choice::Dark);
        assert_eq!(a.preference(), ThemePreference::Dark);
    }

    #[test]
    fn standard_desk_greys_are_plain_greys() {
        for n in 0..=255u8 {
            assert_eq!(STANDARD_DESK.gray(n), Color32::from_gray(n));
        }
    }

    #[test]
    fn retro_themes_keep_their_base_and_text_readable() {
        for c in Choice::RETRO {
            let r = retro(c).unwrap();
            let a = Appearance { choice: c, ..Default::default() };
            let want = if r.look.dark { ThemePreference::Dark } else { ThemePreference::Light };
            assert_eq!(a.preference(), want, "{c:?}");
            // Text stands well clear of the panels behind it.
            let lum = |c: Color32| 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
            assert!((lum(r.look.text) - lum(r.look.panel)).abs() > 120.0, "{c:?}");
            assert!((lum(r.desk.gray(230)) - lum(r.desk.gray(16))).abs() > 120.0, "{c:?}");
            // Nothing else is clip red.
            for x in [r.desk.wave, r.desk.playhead, r.desk.mark, r.desk.accent, r.desk.meter_high] {
                assert_ne!(x, CLIP_RED, "{c:?}");
            }
        }
    }

    /// WCAG 2.2's contrast ratio of two opaque colours (1 to 21).
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let ch = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// A colour with alpha, painted over an opaque background, as the
    /// screen shows it (egui's colours are premultiplied).
    fn over(c: Color32, bg: Color32) -> Color32 {
        let k = 1.0 - f32::from(c.a()) / 255.0;
        let mix = |f: u8, b: u8| (f32::from(f) + f32::from(b) * k).round().min(255.0) as u8;
        Color32::from_rgb(mix(c.r(), bg.r()), mix(c.g(), bg.g()), mix(c.b(), bg.b()))
    }

    #[test]
    fn contrast_matches_wcag_examples() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::from_gray(118), Color32::WHITE) - 4.54).abs() < 0.01);
    }

    /// Light and Dark meet WCAG 2.2 AA: text, hints, links, warnings and
    /// errors at 4.5:1 on the panels, stripes and text boxes; control edges
    /// and the focus ring at 3:1.
    #[test]
    fn standard_meets_aa() {
        for dark in [true, false] {
            let v = standard(dark);
            let panel = v.panel_fill;
            let backs = [panel, over(v.faint_bg_color, panel), v.text_edit_bg_color(), v.window_fill];
            let texts = [
                ("text", v.text_color()),
                ("hint", v.weak_text_color()),
                ("link", v.hyperlink_color),
                ("warning", warn_for(dark)),
                ("error", error_for(dark)),
                ("warn_fg", v.warn_fg_color),
                ("error_fg", v.error_fg_color),
            ];
            for (name, fg) in texts {
                for bg in backs {
                    let c = contrast(over(fg, bg), bg);
                    assert!(c >= 4.5, "dark={dark}: {name} {fg:?} on {bg:?} is {c:.2}:1");
                }
            }
            // Text on buttons, at rest and under the pointer.
            for w in [&v.widgets.inactive, &v.widgets.hovered] {
                let c = contrast(w.fg_stroke.color, w.weak_bg_fill);
                assert!(c >= 4.5, "dark={dark}: button text is {c:.2}:1");
            }
            // The selected tab or item.
            let c = contrast(v.selection.stroke.color, v.selection.bg_fill);
            assert!(c >= 4.5, "dark={dark}: selected text is {c:.2}:1");
            // A control's edge and the focus ring against the panel.
            let c = contrast(v.widgets.inactive.bg_stroke.color, panel);
            assert!(c >= 3.0, "dark={dark}: control edge is {c:.2}:1");
            let c = contrast(focus_color(&v), panel);
            assert!(c >= 3.0, "dark={dark}: focus ring is {c:.2}:1");
            assert!(v.widgets.active.bg_stroke.width >= 2.0);
            // Hints stay quieter than text, so the two still read apart.
            assert!(contrast(v.text_color(), panel) > contrast(v.weak_text_color(), panel) + 1.0);
        }
    }

    /// High contrast meets WCAG 2.2 AAA for text: every text colour at 7:1
    /// on every background it's drawn on; heavy edges and focus ring.
    #[test]
    fn high_contrast_meets_aaa() {
        let v = high_contrast();
        let panel = v.panel_fill;
        let backs = [panel, over(v.faint_bg_color, panel), v.text_edit_bg_color(), v.window_fill];
        let texts = [
            ("text", v.text_color()),
            ("hint", v.weak_text_color()),
            ("link", v.hyperlink_color),
            ("warn_fg", v.warn_fg_color),
            ("error_fg", v.error_fg_color),
            ("ok", HIGH_OK),
        ];
        for (name, fg) in texts {
            for bg in backs {
                let c = contrast(over(fg, bg), bg);
                assert!(c >= 7.0, "{name} {fg:?} on {bg:?} is {c:.2}:1");
            }
        }
        for w in [&v.widgets.inactive, &v.widgets.hovered, &v.widgets.active] {
            let c = contrast(w.fg_stroke.color, w.weak_bg_fill);
            assert!(c >= 7.0, "button text is {c:.2}:1");
        }
        let c = contrast(v.selection.stroke.color, v.selection.bg_fill);
        assert!(c >= 7.0, "selected text is {c:.2}:1");
        let c = contrast(v.widgets.inactive.bg_stroke.color, panel);
        assert!(c >= 7.0, "control edge is {c:.2}:1");
        assert!(v.widgets.inactive.bg_stroke.width >= 2.0);
        HIGH.with(|h| h.set(true));
        let c = contrast(focus_color(&v), panel);
        assert!(c >= 7.0, "focus ring is {c:.2}:1");
        assert_eq!(focus_width(), 3.0);
        HIGH.with(|h| h.set(false));
    }

    #[test]
    fn saved_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appearance.toml");
        let mut a = Appearance { path: Some(path.clone()), ..Default::default() };
        a.set(Choice::Light);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.trim(), "theme = \"light\"");
        let back: Saved = toml::from_str(&text).unwrap();
        assert_eq!(back.theme, Choice::Light);
        a.set(Choice::DeckLcd);
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), "theme = \"deck-lcd\"");
        // Anything unreadable is System.
        let junk: Saved = toml::from_str("theme = \"purple\"").unwrap_or_default();
        assert_eq!(junk.theme, Choice::System);
    }
}

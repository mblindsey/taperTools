//! Light and dark mode.
//!
//! The Theme setting (the button beside Help in the tab bar) is System,
//! Light or Dark, kept in `appearance.toml` in the settings folder. System,
//! the default, follows the computer's own setting and switches with it
//! while the app is open:
//! - macOS and Windows: eframe reads the system theme and is told when it
//!   changes;
//! - Linux: winit can't see it, so a background thread asks the desktop
//!   portal (`org.freedesktop.appearance` `color-scheme`, which GNOME, KDE
//!   and most other desktops answer) every couple of seconds. With no
//!   portal, or no preference set there, the app is dark.
//!
//! The editor's waveform lanes and the mixer dock are dark in both themes,
//! like a mixing desk; the colours of text on the window's own background
//! (warnings, errors) come from [`warn`] and [`error`] so they stay
//! readable on light and dark backgrounds alike.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use eframe::egui::{self, Color32, ThemePreference};
use serde::{Deserialize, Serialize};

/// What the user picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    /// Follow the computer's light or dark setting.
    #[default]
    System,
    Light,
    Dark,
}

impl Choice {
    pub const ALL: [Choice; 3] = [Choice::System, Choice::Light, Choice::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Choice::System => "Match system",
            Choice::Light => "Light",
            Choice::Dark => "Dark",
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
    path: Option<PathBuf>,
    /// The desktop's light/dark preference where eframe can't see it
    /// (Linux), from [`watch_system`]: see [`NONE`], [`LIGHT`], [`DARK`].
    system: Option<Arc<AtomicU8>>,
    /// What was last given to egui, so it's only set when it changes.
    applied: Option<ThemePreference>,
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
        match self.choice {
            Choice::Light => ThemePreference::Light,
            Choice::Dark => ThemePreference::Dark,
            Choice::System => match self.system.as_ref().map(|s| s.load(Ordering::Relaxed)) {
                Some(LIGHT) => ThemePreference::Light,
                Some(DARK) => ThemePreference::Dark,
                // eframe's own idea of the system theme (macOS, Windows),
                // or dark when it has none.
                _ => ThemePreference::System,
            },
        }
    }

    /// Gives egui the theme, once a frame (cheap when nothing changed).
    pub fn apply(&mut self, ctx: &egui::Context) {
        let pref = self.preference();
        if self.applied != Some(pref) {
            ctx.set_theme(pref);
            self.applied = Some(pref);
        }
    }

    /// The Theme button: a menu of System, Light and Dark.
    pub fn button(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let mut picked = None;
        let r = ui
            .menu_button("Theme", |ui| {
                for c in Choice::ALL {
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

/// Draws the rest of `ui` in the dark theme, whichever theme the window
/// is in: for the editor's lanes and the mixer, which paint their own dark
/// backgrounds.
pub fn dark_inside(ui: &mut egui::Ui) {
    if !ui.visuals().dark_mode {
        let dark = ui.ctx().style_of(egui::Theme::Dark).visuals.clone();
        *ui.visuals_mut() = dark;
    }
}

/// A warning's text colour (orange), readable on the window's background.
pub fn warn(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(220, 150, 60)
    } else {
        Color32::from_rgb(170, 95, 0)
    }
}

/// An error's text colour (red), readable on the window's background.
pub fn error(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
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
    fn saved_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appearance.toml");
        let mut a = Appearance { path: Some(path.clone()), ..Default::default() };
        a.set(Choice::Light);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.trim(), "theme = \"light\"");
        let back: Saved = toml::from_str(&text).unwrap();
        assert_eq!(back.theme, Choice::Light);
        // Anything unreadable is System.
        let junk: Saved = toml::from_str("theme = \"purple\"").unwrap_or_default();
        assert_eq!(junk.theme, Choice::System);
    }
}

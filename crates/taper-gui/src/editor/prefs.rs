//! Editor settings that belong to you rather than to a project, kept in
//! `editor.toml` in the settings folder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    return_on_stop: bool,
    scrub: bool,
}

impl Default for Saved {
    fn default() -> Self {
        Saved { return_on_stop: true, scrub: true }
    }
}

/// How the transport behaves.
#[derive(Debug)]
pub struct Prefs {
    /// Stopping (the Space bar or the Stop button) puts the playhead back
    /// where playing started, as most recording programs do by default, so
    /// the next Space plays the same passage again. Off, it stays where the
    /// audio stopped.
    pub return_on_stop: bool,
    /// Dragging the playhead plays the audio as it moves, at the speed and
    /// in the direction of the drag, like rocking a reel to reel's reels by
    /// hand. Off, dragging moves the playhead silently.
    pub scrub: bool,
    /// `None` in tests and when there's no settings folder.
    path: Option<PathBuf>,
}

impl Default for Prefs {
    fn default() -> Self {
        let d = Saved::default();
        Prefs { return_on_stop: d.return_on_stop, scrub: d.scrub, path: None }
    }
}

impl Prefs {
    /// Reads `editor.toml` (the defaults when there's none, or it can't be read).
    pub fn load() -> Prefs {
        let path = taper_core::profile::config_dir().ok().map(|d| d.join("editor.toml"));
        let saved: Saved = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        Prefs { return_on_stop: saved.return_on_stop, scrub: saved.scrub, path }
    }

    /// Changes "Return on stop" and saves it.
    pub fn set_return_on_stop(&mut self, on: bool) {
        if on == self.return_on_stop {
            return;
        }
        self.return_on_stop = on;
        self.save();
    }

    /// Changes "Scrub" and saves it.
    pub fn set_scrub(&mut self, on: bool) {
        if on == self.scrub {
            return;
        }
        self.scrub = on;
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Ok(text) = toml::to_string(&Saved { return_on_stop: self.return_on_stop, scrub: self.scrub }) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_on_stop_is_on_by_default_and_saved() {
        assert!(Prefs::default().return_on_stop);
        let dir = std::env::temp_dir().join(format!("tt-editor-prefs-{}", std::process::id()));
        let path = dir.join("editor.toml");
        let mut p = Prefs { return_on_stop: true, scrub: true, path: Some(path.clone()) };
        p.set_return_on_stop(false);
        let saved: Saved = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!saved.return_on_stop);
        // An empty or older file keeps the default.
        assert!(toml::from_str::<Saved>("").unwrap().return_on_stop);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scrub_is_on_by_default_and_saved_alongside_return_on_stop() {
        assert!(Prefs::default().scrub);
        let dir = std::env::temp_dir().join(format!("tt-editor-prefs-scrub-{}", std::process::id()));
        let path = dir.join("editor.toml");
        let mut p = Prefs { return_on_stop: false, scrub: true, path: Some(path.clone()) };
        p.set_scrub(false);
        let saved: Saved = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!saved.scrub && !saved.return_on_stop);
        // A file from before scrubbing keeps it on.
        assert!(toml::from_str::<Saved>("return_on_stop = false").unwrap().scrub);
        let _ = std::fs::remove_dir_all(dir);
    }
}

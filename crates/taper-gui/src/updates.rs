//! Checking for a newer TaperBench (see [`taper_core::updates`]).
//!
//! With **Check for updates automatically** on in Settings (it's off until
//! you turn it on), TaperBench asks GitHub once when it opens, at most once
//! a day. **Check now** in Settings asks whenever it's pressed. The check
//! runs on a thread of its own; a newer release shows as a line under the
//! tabs, with **Download** (its GitHub page), **Skip this version** and
//! **Not now**, and as a line in the log (which a screen reader reads).

use std::sync::mpsc::{channel, Receiver};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use taper_core::updates::Release;

use crate::help::HelpExt;

/// How long an automatic check counts for.
pub const DAY_SECS: u64 = 24 * 60 * 60;

/// What the last check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Newer(Release),
    UpToDate,
    Failed(String),
}

#[derive(Default)]
pub struct Updates {
    /// The running check, if any: `true` when Check now started it.
    running: Option<(Receiver<Outcome>, bool)>,
    /// What the last check found, for the Settings window.
    pub last: Option<Outcome>,
    /// The newer release the notice under the tabs offers, until it's
    /// downloaded, skipped or put off.
    pub notice: Option<Release>,
    /// Whether this run's automatic check has been thought about.
    started: bool,
}

/// Seconds since 1970, for when the last automatic check was.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether an automatic check is due: it's on, and the last one was a day
/// ago or more (or the clock went back).
pub fn due(on: bool, last: u64, now: u64) -> bool {
    on && (now < last || now - last >= DAY_SECS)
}

impl Updates {
    pub fn checking(&self) -> bool {
        self.running.is_some()
    }

    /// Starts a check on its own thread, unless one is running.
    /// `by_hand`: Check now, whose result shows even for a skipped version.
    pub fn start(&mut self, ctx: &egui::Context, by_hand: bool) {
        if self.running.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = match taper_core::updates::check() {
                Ok(Some(r)) => Outcome::Newer(r),
                Ok(None) => Outcome::UpToDate,
                Err(e) => Outcome::Failed(e.to_string()),
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        self.running = Some((rx, by_hand));
    }

    /// Once a frame: starts the day's automatic check when it's due (and
    /// records when, in `settings`), and takes in a finished check. Returns
    /// a line for the log when a check finds a newer release, or when Check
    /// now finds nothing new or fails.
    pub fn poll(&mut self, ctx: &egui::Context, settings: &mut crate::settings::Settings) -> Option<String> {
        if !self.started {
            self.started = true;
            let now = now_secs();
            if due(settings.saved.check_updates, settings.saved.last_update_check, now) {
                settings.saved.last_update_check = now;
                settings.save();
                self.start(ctx, false);
            }
        }
        let (rx, by_hand) = self.running.as_ref()?;
        let outcome = rx.try_recv().ok()?;
        let by_hand = *by_hand;
        self.running = None;
        self.last = Some(outcome.clone());
        match outcome {
            Outcome::Newer(r) => {
                let skipped = settings.saved.skip_version == r.version;
                if by_hand || !skipped {
                    if by_hand && skipped {
                        // Asked for by hand: offered again from now on.
                        settings.saved.skip_version.clear();
                        settings.save();
                    }
                    let line = format!(
                        "TaperBench {} is out (you have {}): {}",
                        r.version,
                        taper_core::updates::CURRENT,
                        r.url
                    );
                    self.notice = Some(r);
                    return Some(line);
                }
                None
            }
            Outcome::UpToDate if by_hand => {
                Some(format!("TaperBench {} is the newest version.", taper_core::updates::CURRENT))
            }
            Outcome::Failed(e) if by_hand => Some(format!("Couldn't check for updates: {e}")),
            // An automatic check that fails or finds nothing stays quiet.
            _ => None,
        }
    }

    /// What the Settings window says under the check box.
    pub fn status(&self) -> String {
        if self.checking() {
            return "Checking…".into();
        }
        match &self.last {
            Some(Outcome::Newer(r)) => format!("TaperBench {} is out.", r.version),
            Some(Outcome::UpToDate) => format!("You have the newest version ({}).", taper_core::updates::CURRENT),
            Some(Outcome::Failed(e)) => format!("Couldn't check: {e}"),
            None => "Not checked yet.".into(),
        }
    }

    /// The line under the tabs when a newer release was found.
    pub fn notice_bar(&mut self, ui: &mut egui::Ui, settings: &mut crate::settings::Settings) {
        let Some(r) = self.notice.clone() else { return };
        egui::Panel::top("update-notice").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("A newer TaperBench, {}, is out.", r.version));
                if ui.button("Download").help("settings.check_updates").clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(taper_core::updates::download_page(&r)));
                    self.notice = None;
                }
                if ui.button("Skip this version").help("settings.check_updates").clicked() {
                    settings.saved.skip_version = r.version.clone();
                    settings.save();
                    self.notice = None;
                }
                if ui.button("Not now").help("settings.check_updates").clicked() {
                    self.notice = None;
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_check_is_due_once_a_day_and_only_when_on() {
        let now = 1_800_000_000;
        assert!(!due(false, 0, now), "off: never");
        assert!(due(true, 0, now), "never checked");
        assert!(!due(true, now - 60, now), "checked a minute ago");
        assert!(due(true, now - DAY_SECS, now), "a day ago");
        assert!(due(true, now + 60, now), "the clock went back");
    }

    /// A finished check's result: a newer release is offered unless it was
    /// skipped; Check now offers it anyway and forgets the skip.
    #[test]
    fn found_releases_are_offered_unless_skipped() {
        let ctx = egui::Context::default();
        let mut settings = crate::settings::Settings::default();
        let release = Release { version: "9.9.9".into(), url: "https://example.com".into() };
        let finish = |u: &mut Updates, s: &mut crate::settings::Settings, by_hand: bool| {
            let (tx, rx) = channel();
            tx.send(Outcome::Newer(release.clone())).unwrap();
            u.started = true;
            u.running = Some((rx, by_hand));
            u.poll(&ctx, s)
        };
        let mut u = Updates::default();
        assert!(finish(&mut u, &mut settings, false).unwrap().contains("9.9.9"));
        assert_eq!(u.notice.as_ref(), Some(&release));

        settings.saved.skip_version = "9.9.9".into();
        let mut u = Updates::default();
        assert_eq!(finish(&mut u, &mut settings, false), None);
        assert_eq!(u.notice, None);
        assert!(finish(&mut u, &mut settings, true).is_some());
        assert_eq!(u.notice.as_ref(), Some(&release));
        assert!(settings.saved.skip_version.is_empty());
    }
}

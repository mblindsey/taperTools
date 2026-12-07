//! Tools › CD lookup: the disc IDs of the Files tab's tracks, and their
//! names from MusicBrainz (and GnuDB, with the profile's email address),
//! written to the files' tags on request. The work is in
//! [`taper_core::disc`].

use eframe::egui;
use taper_core::disc::{self, DiscInfo};
use taper_core::tags::{self, WriteMode};

use crate::help::HelpExt;
use crate::{App, Msg};

/// The CD lookup section's state.
#[derive(Default)]
pub struct CdState {
    /// Matches from the last lookup, and which one is chosen.
    pub matches: Vec<DiscInfo>,
    pub chosen: usize,
    /// The files the matches are for, in disc order.
    pub files: Vec<std::path::PathBuf>,
}

impl App {
    pub(crate) fn cd_lookup_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "The Files tab's files, in order, as the tracks of one CD (CD audio, one file per track): \
             their disc IDs, and the artist, album and track names MusicBrainz has for the disc.",
        );
        let files = self.lossless_targets();
        let email =
            self.selected_profile.as_deref().and_then(|n| self.store.get(n)).and_then(|p| p.gnudb_email.clone());
        let has_email = email.is_some();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.busy() && !files.is_empty(),
                    egui::Button::new(format!("Look up {} tracks", files.len())),
                )
                .help("cd.lookup")
                .clicked()
            {
                self.cd.matches.clear();
                self.cd.files = files.clone();
                self.start(ctx, "CD lookup", move |r| {
                    let (toc, warnings) = match disc::toc_from_files(&files, None) {
                        Ok(t) => t,
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            return false;
                        }
                    };
                    for w in warnings {
                        r.line(format!("Warning: {w}"));
                    }
                    let (a1, a2) = toc.accuraterip_ids();
                    r.line(format!(
                        "Disc IDs: MusicBrainz {}, freedb {:08x}, AccurateRip {a1:08x}-{a2:08x}",
                        toc.musicbrainz_id(),
                        toc.freedb_id()
                    ));
                    match disc::lookup(&toc, email.as_deref()) {
                        Ok(found) => {
                            r.line(format!(
                                "{} match{} in MusicBrainz{}",
                                found.len(),
                                if found.len() == 1 { "" } else { "es" },
                                if email.is_some() { " and GnuDB" } else { "" }
                            ));
                            r.send(Msg::Disc(found));
                            true
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
            if !has_email {
                ui.weak("GnuDB too: add your email to the profile (Show info › Edit profiles).").help("cd.gnudb");
            }
        });
        if self.cd.matches.is_empty() {
            return;
        }
        ui.separator();
        for (i, d) in self.cd.matches.iter().enumerate() {
            let mut extra: Vec<String> = d.date.iter().cloned().collect();
            extra.extend(d.detail.iter().cloned());
            if let Some((n, of)) = d.disc {
                extra.push(format!("disc {n} of {of}"));
            }
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.cd.chosen, i, format!("{} - {}", d.artist, d.title)).help("cd.match");
                ui.weak(format!("{} · {}", extra.join(", "), d.source));
                if d.url.starts_with("https://") {
                    ui.hyperlink_to("page", &d.url);
                }
            });
        }
        let Some(d) = self.cd.matches.get(self.cd.chosen).cloned() else { return };
        egui::Grid::new("cd_tracks").num_columns(2).striped(true).show(ui, |ui| {
            for (i, t) in d.tracks.iter().enumerate() {
                ui.label(format!("{:>2}", i + 1));
                ui.label(match &t.artist {
                    Some(a) => format!("{a} - {}", t.title),
                    None => t.title.clone(),
                });
                ui.end_row();
            }
        });
        let files = self.cd.files.clone();
        if ui
            .add_enabled(
                !self.busy() && files.len() == d.tracks.len(),
                egui::Button::new("Write these tags to the files"),
            )
            .help("cd.write_tags")
            .clicked()
        {
            self.start(ctx, "CD tags", move |r| {
                crate::each(&r, &files, |f| {
                    let i = files.iter().position(|x| x == f).unwrap_or(0);
                    tags::write(f, &disc::track_tags(&d, i), WriteMode::Merge).map_err(crate::s)?;
                    Ok(d.tracks.get(i).map(|t| t.title.clone()).unwrap_or_default())
                })
            });
        }
    }
}

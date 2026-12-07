//! Tools › CD lookup: the disc IDs of the Files tab's tracks, and their
//! names from MusicBrainz (and GnuDB, with the profile's email address),
//! written to the files' tags on request. The work is in
//! [`taper_core::disc`].
//!
//! Tools › Rip a CD: secure ripping from a drive, with a lookup for names
//! and an AccurateRip check ([`taper_core::rip`]). The ripped tracks join
//! the Files tab.

use std::path::PathBuf;

use eframe::egui;
use taper_core::disc::{self, DiscInfo};
use taper_core::ops::OutputSpec;
use taper_core::rip::{self, DriveInfo, Progress, ReadOptions, RipOptions};
use taper_core::tags::{self, WriteMode};
use taper_core::OutputFormat;

use crate::help::HelpExt;
use crate::{App, Msg, Reporter};

/// The CD sections' state.
pub struct CdState {
    /// Matches from the last lookup, and which one is chosen.
    pub matches: Vec<DiscInfo>,
    pub chosen: usize,
    /// The files the matches are for, in disc order (empty: the disc in
    /// the drive).
    pub files: Vec<std::path::PathBuf>,
    /// Rip a CD: the drives found (None until looked for), the chosen one,
    /// its read offset, and the rip settings.
    pub drives: Option<Vec<DriveInfo>>,
    pub drive: usize,
    pub offset: i32,
    /// The drive whose offset `offset` shows.
    pub offset_for: String,
    pub burst: bool,
    pub format: Option<OutputFormat>,
    pub out_dir: Option<PathBuf>,
    pub accuraterip: bool,
    /// Matches in `matches` are for the disc in the drive.
    pub matches_for_drive: bool,
}

impl Default for CdState {
    fn default() -> Self {
        CdState {
            matches: Vec::new(),
            chosen: 0,
            files: Vec::new(),
            drives: None,
            drive: 0,
            offset: 0,
            offset_for: String::new(),
            burst: false,
            format: None,
            out_dir: None,
            accuraterip: true,
            matches_for_drive: false,
        }
    }
}

/// Rip a CD's progress, for the log and the progress bar.
fn report(r: &Reporter, p: Progress) {
    match p {
        Progress::Stage(s) => r.line(format!("{s}...")),
        Progress::Sectors(d, t) => r.progress(d as usize, t as usize),
        Progress::Note(n) => r.line(format!("  {n}")),
    }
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
                self.cd.matches_for_drive = false;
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
        if self.cd.matches.is_empty() || self.cd.matches_for_drive {
            return;
        }
        ui.separator();
        self.matches_list(ui);
        let Some(d) = self.cd.matches.get(self.cd.chosen).cloned() else { return };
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

    pub(crate) fn rip_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Rips an audio CD securely: every sector is read twice and re-read where the reads differ, the drive's \
             read offset is corrected, and each track is checked against AccurateRip. The tracks join the Files tab.",
        );
        if self.cd.drives.is_none() {
            self.cd.drives = Some(rip::drives());
        }
        let drives = self.cd.drives.clone().unwrap_or_default();
        let busy = self.busy();
        ui.horizontal(|ui| {
            ui.label("Drive").help("rip.drive");
            if drives.is_empty() {
                ui.weak(if cfg!(target_os = "macos") {
                    "No drive with a CD in it found. Insert a CD, then Look again."
                } else {
                    "No CD drive found."
                });
            } else {
                self.cd.drive = self.cd.drive.min(drives.len() - 1);
                egui::ComboBox::from_id_salt("rip_drive")
                    .selected_text(format!("{}  ({})", drives[self.cd.drive].name, drives[self.cd.drive].path))
                    .show_ui(ui, |ui| {
                        for (i, d) in drives.iter().enumerate() {
                            ui.selectable_value(&mut self.cd.drive, i, format!("{}  ({})", d.name, d.path));
                        }
                    })
                    .response
                    .help("rip.drive");
            }
            if ui.button("Look again").help("rip.drive").clicked() {
                self.cd.drives = Some(rip::drives());
            }
        });
        let Some(d) = drives.get(self.cd.drive).cloned() else { return };
        // The offset remembered for this drive.
        if self.cd.offset_for != d.name {
            self.cd.offset = self.store.drive_offsets.get(&d.name).copied().unwrap_or(0);
            self.cd.offset_for = d.name.clone();
        }
        let known = self.store.drive_offsets.contains_key(&d.name);
        ui.horizontal(|ui| {
            ui.label("Read offset (samples)").help("rip.offset");
            if ui.add(egui::DragValue::new(&mut self.cd.offset).range(-2940..=2940)).help("rip.offset").changed() {
                self.store.drive_offsets.insert(d.name.clone(), self.cd.offset);
                let _ = self.store.save();
            }
            if !known {
                ui.colored_label(egui::Color32::from_rgb(220, 160, 60), "not set yet").help("rip.offset");
            }
            if ui.add_enabled(!busy, egui::Button::new("Find offset")).help("rip.find_offset").clicked() {
                let path = d.path.clone();
                self.start(ctx, "Find read offset", move |r| {
                    let found =
                        rip::open(&path).and_then(|mut drv| rip::detect_offset(drv.as_mut(), &mut |p| report(&r, p)));
                    match found {
                        Ok(v) if !v.is_empty() => {
                            for (o, c) in v.iter().take(5) {
                                r.line(format!("  offset {o:+}: confidence {c}"));
                            }
                            r.line(format!("Read offset: {:+} (confidence {})", v[0].0, v[0].1));
                            r.send(Msg::DriveOffset(v[0].0));
                            true
                        }
                        Ok(_) => {
                            r.line("FAILED  no offset matched AccurateRip with this disc; try another popular CD");
                            false
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
            ui.hyperlink_to("AccurateRip's drive list", "http://www.accuraterip.com/driveoffsets.htm");
        });
        ui.horizontal(|ui| {
            ui.label("Format").help("rip.format");
            let f = self.cd.format.get_or_insert(OutputFormat::Flac);
            egui::ComboBox::from_id_salt("rip_fmt").selected_text(f.extension().to_uppercase()).show_ui(ui, |ui| {
                for o in [
                    OutputFormat::Flac,
                    OutputFormat::Wav,
                    OutputFormat::Aiff,
                    OutputFormat::WavPack,
                    OutputFormat::Ape,
                ] {
                    ui.selectable_value(f, o, o.extension().to_uppercase());
                }
            });
            ui.checkbox(&mut self.cd.burst, "Quick (one read)").help("rip.burst");
            ui.checkbox(&mut self.cd.accuraterip, "Check with AccurateRip").help("rip.accuraterip");
        });
        let music = dirs_music().map(|d| d.display().to_string()).unwrap_or_else(|| "your Music folder".into());
        crate::pick_dir_button_or(ui, "Into folder:", "rip.out_dir", &mut self.cd.out_dir, &music);
        let email =
            self.selected_profile.as_deref().and_then(|n| self.store.get(n)).and_then(|p| p.gnudb_email.clone());
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("Look up disc")).help("rip.lookup").clicked() {
                self.cd.matches.clear();
                self.cd.files.clear();
                self.cd.matches_for_drive = true;
                let path = d.path.clone();
                self.start(ctx, "CD lookup", move |r| {
                    let toc = match rip::open(&path).and_then(|mut drv| drv.read_toc()) {
                        Ok(t) => t.toc,
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            return false;
                        }
                    };
                    r.line(format!("{} tracks; MusicBrainz disc ID {}", toc.tracks.len(), toc.musicbrainz_id()));
                    match disc::lookup(&toc, email.as_deref()) {
                        Ok(found) => {
                            r.line(format!("{} matches", found.len()));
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
            let chosen = self.cd.matches_for_drive.then(|| self.cd.matches.get(self.cd.chosen).cloned()).flatten();
            let label = match &chosen {
                Some(m) => format!("Rip \u{201c}{} - {}\u{201d}", m.artist, m.title),
                None => "Rip".to_string(),
            };
            if ui.add_enabled(!busy, egui::Button::new(label)).help("rip.rip").clicked() {
                self.store.drive_offsets.insert(d.name.clone(), self.cd.offset);
                let _ = self.store.save();
                let format = self.cd.format.unwrap_or(OutputFormat::Flac);
                let opts = RipOptions {
                    offset: self.cd.offset,
                    read: ReadOptions { secure: !self.cd.burst, ..Default::default() },
                    spec: OutputSpec { format, ..Default::default() },
                    dir: self.cd.out_dir.clone().or_else(dirs_music).unwrap_or_else(|| PathBuf::from(".")),
                    info: chosen,
                    tracks: Vec::new(),
                    accuraterip: self.cd.accuraterip,
                };
                let path = d.path.clone();
                self.start(ctx, "Rip", move |r| {
                    let cancel = || r.cancelled();
                    let result = rip::open(&path)
                        .and_then(|mut drv| rip::rip(drv.as_mut(), &opts, &mut |p| report(&r, p), &cancel));
                    match result {
                        Ok(rep) => {
                            for l in rep.log_text.lines().skip_while(|l| !l.starts_with("Reading:")) {
                                r.line(l);
                            }
                            r.line(format!("Log: {}", rep.log.display()));
                            r.send(Msg::AddFiles(rep.tracks.iter().map(|t| t.path.clone()).collect()));
                            rep.ok
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
        });
        if self.cd.matches_for_drive && !self.cd.matches.is_empty() {
            self.matches_list(ui);
        }
    }

    /// The lookup's matches, to choose one, and the chosen one's tracks.
    fn matches_list(&mut self, ui: &mut egui::Ui) {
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
        let Some(d) = self.cd.matches.get(self.cd.chosen) else { return };
        egui::Grid::new(ui.next_auto_id()).num_columns(2).striped(true).show(ui, |ui| {
            for (i, t) in d.tracks.iter().enumerate() {
                ui.label(format!("{:>2}", i + 1));
                ui.label(match &t.artist {
                    Some(a) => format!("{a} - {}", t.title),
                    None => t.title.clone(),
                });
                ui.end_row();
            }
        });
    }
}

/// The user's Music folder, where rips go unless another is chosen.
fn dirs_music() -> Option<PathBuf> {
    taper_core::util::music_dir()
}

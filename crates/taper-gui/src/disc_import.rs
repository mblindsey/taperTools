//! Tools › Import from disc: copy the shows on a data disc (CD-R, DVD,
//! BD-R of `.shn`, `.flac`, ... files) to a folder, retrying unreadable
//! sectors, then check the copies against the shows' checksum files. The
//! work is in [`taper_core::discimport`].

use std::path::PathBuf;

use eframe::egui;
use taper_core::discimport::{self, DiscScan, ImportOptions, Progress, RealDisc};

use taper_core::ops::OutputSpec;
use taper_core::OutputFormat;

use crate::help::HelpExt;
use crate::pick::FilterExt;
use crate::{App, Msg};

/// The section's state.
pub struct ImportState {
    /// Data discs mounted now (None until looked for).
    pub discs: Option<Vec<PathBuf>>,
    /// The disc (or folder) to import.
    pub source: Option<PathBuf>,
    /// What's on it, and which shows are ticked.
    pub scan: Option<DiscScan>,
    pub ticked: Vec<bool>,
    /// Read the source when the section is next drawn (a right-click
    /// launch, or a new choice).
    pub needs_scan: bool,
    pub retries: u32,
    pub verify: bool,
    pub restore_names: bool,
    /// For an audio CD image: the tracks' format.
    pub format: OutputFormat,
}

impl Default for ImportState {
    fn default() -> Self {
        let d = ImportOptions::default();
        ImportState {
            discs: None,
            source: None,
            scan: None,
            ticked: Vec::new(),
            needs_scan: false,
            retries: d.retries,
            verify: d.verify,
            restore_names: d.restore_names,
            format: OutputFormat::Flac,
        }
    }
}

fn mb(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else {
        format!("{} MB", bytes.div_ceil(1 << 20))
    }
}

impl App {
    /// Use `path` as the disc to import (a right-click on a disc or folder).
    pub(crate) fn import_from(&mut self, path: PathBuf) {
        self.dimport.source = Some(path);
        self.dimport.scan = None;
        self.dimport.needs_scan = true;
    }

    pub(crate) fn import_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Copies the shows on a data disc (CD-R, DVD or Blu-ray of .shn, .flac or other files) to a folder before \
             the disc fails. Unreadable spots are read again, and the copies are checked against the checksum \
             files that came with each show. For audio CDs, use Rip a CD.",
        );
        if self.dimport.discs.is_none() {
            self.dimport.discs = Some(discimport::data_discs());
        }
        let busy = self.busy();
        let discs = self.dimport.discs.clone().unwrap_or_default();
        let mut chosen = None;
        ui.horizontal(|ui| {
            let l = ui.label("Disc").help("import.source");
            let shown = self.dimport.source.as_ref().map(|p| p.display().to_string());
            egui::ComboBox::from_id_salt("import_disc")
                .selected_text(shown.clone().unwrap_or_else(|| {
                    if discs.is_empty() { "No data disc found" } else { "Choose a disc" }.to_string()
                }))
                .show_ui(ui, |ui| {
                    for d in &discs {
                        if ui
                            .selectable_label(self.dimport.source.as_ref() == Some(d), d.display().to_string())
                            .clicked()
                        {
                            chosen = Some(d.clone());
                        }
                    }
                })
                .response
                .labelled_by(l.id)
                .help("import.source");
            if ui.button("Choose folder…").help("import.source").clicked() {
                let mut dlg = rfd::FileDialog::new();
                if let Some(d) = discs.first() {
                    dlg = dlg.set_directory(d);
                }
                chosen = dlg.pick_folder();
            }
            if ui.button("CD image (.cue)…").help("import.image").clicked() {
                chosen = rfd::FileDialog::new().filter("Cue sheet", &["cue"]).pick_file();
            }
            if ui.button("Look again").help("import.source").clicked() {
                self.dimport.discs = Some(discimport::data_discs());
                if self.dimport.source.is_some() {
                    self.dimport.needs_scan = true;
                }
            }
        });
        if let Some(c) = chosen {
            self.import_from(c);
        }
        let image = self.dimport.source.clone().filter(|p| taper_core::util::has_ext(p, &["cue"]));
        if let Some(cue) = image {
            self.dimport.needs_scan = false;
            self.image_controls(ui, ctx, cue);
            return;
        }
        if self.dimport.needs_scan && !busy {
            self.dimport.needs_scan = false;
            if let Some(src) = self.dimport.source.clone() {
                self.start(ctx, "Read disc", move |r| match discimport::scan(&src) {
                    Ok(s) => {
                        r.line(format!("{}: {} show(s), {}", src.display(), s.shows.len(), mb(s.bytes())));
                        let ok = s.unreadable.is_empty();
                        for (p, why) in &s.unreadable {
                            r.line(format!("FAILED  can't read {}: {why}", p.display()));
                        }
                        r.send(Msg::ImportScan(s));
                        ok
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                });
            }
        }
        if let Some(scan) = &self.dimport.scan {
            if scan.shows.is_empty() {
                ui.weak("No files on this disc.");
            }
            self.dimport.ticked.resize(scan.shows.len(), true);
            for (s, t) in scan.shows.iter().zip(self.dimport.ticked.iter_mut()) {
                ui.horizontal(|ui| {
                    ui.checkbox(t, egui::RichText::new(&s.name).strong()).help("import.shows");
                    ui.weak(format!("{} files, {} audio, {}", s.files.len(), s.audio, mb(s.bytes)));
                    if s.checksums == 0 {
                        ui.colored_label(crate::theme::warn(ui), "no checksum files").help("import.no_checksums");
                    }
                });
            }
            for (p, why) in &scan.unreadable {
                ui.colored_label(crate::theme::error(ui), format!("Can't read {}: {why}", p.display()));
            }
        }
        let before = self.store.import_dest.clone();
        let music = taper_core::util::music_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "your Music folder".into());
        crate::pick_dir_button_or(ui, "Into folder:", "import.dest", &mut self.store.import_dest, &music);
        if self.store.import_dest != before {
            let _ = self.store.save();
        }
        ui.horizontal(|ui| {
            let l = ui.label("Retries").help("import.retries");
            ui.add(egui::DragValue::new(&mut self.dimport.retries).range(0..=20))
                .labelled_by(l.id)
                .help("import.retries");
            ui.checkbox(&mut self.dimport.verify, "Check against checksum files").help("import.verify");
            ui.add_enabled(
                self.dimport.verify,
                egui::Checkbox::new(&mut self.dimport.restore_names, "Restore shortened names"),
            )
            .help("import.restore_names");
        });
        let Some(scan) = self.dimport.scan.as_ref() else { return };
        let only: Vec<String> =
            scan.shows.iter().zip(&self.dimport.ticked).filter(|(_, t)| **t).map(|(s, _)| s.name.clone()).collect();
        let label = match only.len() {
            1 => format!("Import \u{201c}{}\u{201d}", only[0]),
            n => format!("Import {n} shows"),
        };
        if ui.add_enabled(!busy && !only.is_empty(), egui::Button::new(label)).help("import.import").clicked() {
            let opts = ImportOptions {
                dest: self.store.import_dest.clone().or_else(taper_core::util::music_dir).unwrap_or_else(|| ".".into()),
                retries: self.dimport.retries,
                verify: self.dimport.verify,
                restore_names: self.dimport.restore_names,
                only,
                ..Default::default()
            };
            let src = scan.root.clone();
            self.start(ctx, "Import from disc", move |r| {
                let mut progress = |p: Progress| match p {
                    Progress::Show(s) => {
                        r.line(format!("Copying {s}..."));
                        r.stage(format!("Copying {s}"));
                    }
                    Progress::Note(n) => r.line(n),
                    Progress::Bytes(d, t) => r.bytes(d, t),
                };
                let cancel = || r.cancelled();
                match discimport::import(&RealDisc, &src, &opts, &mut progress, &cancel) {
                    Ok(rep) => {
                        for l in rep.text().lines() {
                            r.line(l);
                        }
                        rep.ok()
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                }
            });
        }
    }

    /// An audio CD image: its tracks written out as files.
    fn image_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, cue: PathBuf) {
        ui.label("An audio CD image: its tracks are cut at the cue sheet's track marks, gaplessly.");
        let busy = self.busy();
        ui.horizontal(|ui| {
            let l = ui.label("Format").help("import.image_format");
            let f = &mut self.dimport.format;
            egui::ComboBox::from_id_salt("img_fmt")
                .selected_text(f.extension().to_uppercase())
                .show_ui(ui, |ui| {
                    for o in [OutputFormat::Flac, OutputFormat::Wav, OutputFormat::Aiff, OutputFormat::WavPack] {
                        ui.selectable_value(f, o, o.extension().to_uppercase());
                    }
                })
                .response
                .labelled_by(l.id);
        });
        let before = self.store.import_dest.clone();
        let music = taper_core::util::music_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "your Music folder".into());
        crate::pick_dir_button_or(ui, "Into folder:", "import.dest", &mut self.store.import_dest, &music);
        if self.store.import_dest != before {
            let _ = self.store.save();
        }
        if ui.add_enabled(!busy, egui::Button::new("Write the tracks")).help("import.image").clicked() {
            let dest =
                self.store.import_dest.clone().or_else(taper_core::util::music_dir).unwrap_or_else(|| ".".into());
            let stem = cue.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "CD".into());
            let spec = OutputSpec { format: self.dimport.format, dir: Some(dest.join(stem)), ..Default::default() };
            self.start(ctx, "CD image", move |r| {
                match taper_core::cdimage::extract(&cue, &spec, &mut |d, t| r.tracks(d, t)) {
                    Ok((files, notes)) => {
                        for n in notes {
                            r.line(n);
                        }
                        for f in &files {
                            r.line(format!("OK      {}", f.display()));
                        }
                        r.send(Msg::AddFiles(files));
                        true
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                }
            });
        }
    }
}

//! The Upload tab, after Render: share the folder Render made. Upload it to
//! archive.org (the Live Music Archive, or the Taper's Section for
//! taper-friendly bands without an LMA collection), copy it to another folder (a NAS, a drive, or a
//! Dropbox / Google Drive / Box / OneDrive folder, which their apps then
//! upload), or make a .torrent of it.
//!
//! The archive.org keys live in the system keychain (see `secrets`), never
//! in a project or settings file, and never in the log.

use std::sync::mpsc::{channel, Receiver};

use super::*;
use taper_core::online::LmaBand;
use taper_core::upload::lma::{Destination, LmaCheck};
use taper_core::upload::{self, lma, CloudFolder};

type BandLookup = Result<Option<LmaBand>, String>;
/// A look at a folder's files for a destination: the folder, the
/// destination, the files sorted, the running time and the format tag.
type Scan = (PathBuf, Destination, Result<lma::Files, String>, String, String);

#[derive(Default)]
pub(crate) struct UploadState {
    /// The folder to share; `None` uses the one Render writes to.
    pub folder: Option<PathBuf>,
    /// The archive.org S3 keys, as typed or loaded from the keychain.
    keys: lma::Keys,
    keys_loaded: bool,
    /// Save the keys in the system keychain when uploading.
    remember: bool,
    keys_note: String,
    /// Live Music Archive or Taper's Section.
    destination: Destination,
    /// The item's identifier; follows the show's details until edited.
    identifier: String,
    identifier_edited: bool,
    /// The band's LMA collection and abbreviation.
    collection: String,
    abbr: String,
    band_note: String,
    band_rx: Option<Receiver<BandLookup>>,
    /// What the last look-up found, and for which artist: the Taper's
    /// Section is only for bands without an LMA collection.
    lma_check: (String, LmaCheck),
    /// The person's confirmation that the band allows it.
    allowed: bool,
    /// The last look at a folder's files (for a destination), and its
    /// running time and format.
    scan: Option<Scan>,
    /// The folder's info file, from that look.
    info_txt: Option<String>,
    /// Copy: where to, and whether to replace files already there.
    dest: Option<PathBuf>,
    overwrite: bool,
    clouds: Option<Vec<CloudFolder>>,
}

impl App {
    /// The folder the Upload tab works on: the one chosen, or the one
    /// Render writes to once it exists.
    fn upload_folder(&self) -> Option<PathBuf> {
        self.upload.folder.clone().or_else(|| self.render_folder().filter(|f| f.is_dir()))
    }

    pub(crate) fn upload_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        help::heading(ui, "Upload", "tab.upload");
        ui.label(
            "Share the finished show folder. Upload it to archive.org (the Live Music Archive or the Taper's \
             Section), copy it to another folder (a NAS, a USB drive, or your Dropbox, Google Drive, Box or OneDrive folder), or make a .torrent of it.",
        );
        let folder = self.upload_folder();
        ui.horizontal(|ui| {
            ui.label("Show folder:").help("upload.folder");
            match &folder {
                Some(f) => ui.monospace(f.display().to_string()),
                None => ui.weak("none yet: render the show, or choose a folder"),
            };
            if ui.button("Choose…").help("upload.folder").clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.upload.folder = Some(d);
                }
            }
            if self.upload.folder.is_some() && ui.button("Use the folder Render made").clicked() {
                self.upload.folder = None;
            }
        });
        let Some(folder) = folder else { return };
        self.scan_upload_folder(&folder, false);
        if let Some((_, _, Ok(files), runtime, _)) = &self.upload.scan {
            ui.weak(format!(
                "{} files, {}, running time {runtime}",
                files.upload.len() + files.skipped.len(),
                human_size(upload::total_size(&folder, &files.upload))
            ));
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("upload").auto_shrink(false).show(ui, |ui| {
            let sections: [(&str, &str, ToolSection); 3] = [
                ("archive.org: Live Music Archive or Taper's Section", "upload.lma", App::lma_section),
                ("Copy to a folder, drive or cloud folder", "upload.copy", App::copy_section),
                ("Torrent", "upload.torrent", App::upload_torrent_section),
            ];
            for (i, (title, key, f)) in sections.into_iter().enumerate() {
                egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                    .id_salt(key)
                    .default_open(i == 0)
                    .show(ui, |ui| f(self, ui, ctx))
                    .header_response
                    .help(key);
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak("WeTransfer closed its public API, so TaperTools can't send to it directly: copy the folder,")
                    .help("upload.other");
                ui.hyperlink_to("open WeTransfer", "https://wetransfer.com/").help("upload.other");
                ui.weak("and drop the folder (or a .zip of it) on the page.");
            });
        });
    }

    /// Look at the folder's files (again when `force`, or when the folder
    /// or the destination changed).
    fn scan_upload_folder(&mut self, folder: &Path, force: bool) {
        let dest = self.upload.destination;
        if !force && self.upload.scan.as_ref().is_some_and(|(f, d, ..)| f == folder && *d == dest) {
            return;
        }
        let files = lma::files(folder, dest).map_err(|e| e.to_string());
        let (runtime, format) = match &files {
            Ok(f) => (lma::runtime(folder, &f.upload), format_tag(folder, &f.upload)),
            Err(_) => (String::new(), String::new()),
        };
        // The folder's info file (its first .txt), read once per look.
        self.upload.info_txt = files.as_ref().ok().and_then(|f| {
            let txt = f.upload.iter().find(|p| taper_core::util::has_ext(p, &["txt"]))?;
            std::fs::read_to_string(folder.join(txt)).ok()
        });
        self.upload.scan = Some((folder.to_path_buf(), dest, files, runtime, format));
    }

    /// The archive.org item these details make.
    fn lma_item(&self) -> lma::Item {
        let info = self.show.info(self.current_profile(), &[], None, None);
        let runtime = self.upload.scan.as_ref().map(|s| s.3.clone()).unwrap_or_default();
        // The LMA check holds only for the artist it was made for.
        let lma_check = match &self.upload.lma_check {
            (band, check) if band == self.show.artist.trim() => check.clone(),
            _ => LmaCheck::NotChecked,
        };
        // The info file goes up as the Taper's Section's description: the
        // folder's own .txt when there is one, else what Render would write.
        let info_text = if self.upload.destination == Destination::TapersSection {
            self.upload
                .info_txt
                .clone()
                .unwrap_or_else(|| taper_core::project::Show::from(&self.show).info_file_text(&info))
        } else {
            String::new()
        };
        lma::Item {
            destination: self.upload.destination,
            lma_check,
            info_text,
            identifier: self.upload.identifier.trim().to_string(),
            collection: self.upload.collection.trim().to_string(),
            band: info.artist.unwrap_or_default(),
            date: info.date,
            venue: info.venue.unwrap_or_default(),
            city: info.city.unwrap_or_default(),
            source: info.source.unwrap_or_default(),
            lineage: info.lineage.unwrap_or_default(),
            taper: info.taper.unwrap_or_default(),
            transferer: info.transfer.unwrap_or_default(),
            runtime,
            setlist: self.show.songs(),
            notes: info.notes.join("\n"),
        }
    }

    /// The identifier the show's details suggest.
    fn suggested_identifier(&self) -> String {
        let info = self.show.info(self.current_profile(), &[], None, None);
        let abbr = if self.upload.abbr.trim().is_empty() {
            let band = info.artist.clone().unwrap_or_default();
            taper_core::bands::resolve_offline(&self.store, &band)
                .map(|(a, _)| a)
                .unwrap_or_else(|| taper_core::bands::initials(&band))
        } else {
            self.upload.abbr.trim().to_string()
        };
        let source = source_tag(info.source.as_deref().unwrap_or(""));
        let taper = info.taper.as_deref().unwrap_or("").split_whitespace().last().unwrap_or("").to_string();
        let format = self.upload.scan.as_ref().map(|s| s.4.clone()).unwrap_or_default();
        lma::suggest_identifier(&abbr, info.date, &[source, &taper, &format])
    }

    fn poll_band(&mut self) {
        let Some(rx) = &self.upload.band_rx else { return };
        let Ok(res) = rx.try_recv() else { return };
        self.upload.band_rx = None;
        let band = self.show.artist.trim().to_string();
        match res {
            Ok(Some(b)) => {
                let same = same_band(&b.title, &band);
                self.upload.band_note = if same {
                    format!("Found on the Live Music Archive: {} (collection {}).", b.title, b.collection)
                } else {
                    format!(
                        "No collection named {band} on the Live Music Archive; the closest is {} (collection {}).",
                        b.title, b.collection
                    )
                };
                // Only an exact match keeps a band out of the Taper's Section.
                let check = if same { LmaCheck::OnLma(b.collection.clone()) } else { LmaCheck::NotOnLma };
                self.upload.lma_check = (band, check);
                self.upload.collection = b.collection;
                if let Some(a) = b.abbreviation {
                    self.upload.abbr = a;
                }
            }
            Ok(None) => {
                self.upload.band_note = "This band has no Live Music Archive collection, so its shows can't go to the \
                                         LMA itself (the band has to give the archive permission first). If the band \
                                         is taper-friendly, upload to the Taper's Section."
                    .into();
                self.upload.lma_check = (band, LmaCheck::NotOnLma);
            }
            Err(e) => self.upload.band_note = format!("Lookup failed: {e}"),
        }
    }

    fn lma_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.poll_band();
        if !self.upload.keys_loaded {
            self.upload.keys_loaded = true;
            match secrets::load_archive_keys() {
                Ok(Some(k)) => {
                    self.upload.keys = k;
                    self.upload.remember = true;
                    self.upload.keys_note = "Keys loaded from the system keychain.".into();
                }
                Ok(None) => self.upload.remember = true,
                Err(e) => self.upload.keys_note = format!("Couldn't read saved keys: {e}."),
            }
        }
        ui.label(
            "Makes a new item on archive.org with these files and the show's details from Show info. Only lossless \
             files. The Live Music Archive takes bands that have given it permission; the Taper's Section takes \
             taper-friendly bands without an LMA collection.",
        );
        ui.horizontal(|ui| {
            ui.label("Upload to").help("upload.destination");
            for d in [Destination::Lma, Destination::TapersSection] {
                ui.radio_value(&mut self.upload.destination, d, d.name()).help("upload.destination");
            }
        });
        let ts = self.upload.destination == Destination::TapersSection;
        if let Some(folder) = self.upload_folder() {
            // The file checks differ between the two.
            self.scan_upload_folder(&folder, false);
        }

        help::section(ui, "Your archive.org keys", "upload.keys");
        egui::Grid::new("lma-keys").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Access key").help("upload.keys");
            ui.add(egui::TextEdit::singleline(&mut self.upload.keys.access).desired_width(220.0)).help("upload.keys");
            ui.end_row();
            ui.label("Secret key").help("upload.keys");
            ui.add(egui::TextEdit::singleline(&mut self.upload.keys.secret).password(true).desired_width(220.0))
                .help("upload.keys");
            ui.end_row();
        });
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to("Get your keys (archive.org/account/s3.php)", "https://archive.org/account/s3.php")
                .help("upload.keys");
            ui.checkbox(&mut self.upload.remember, "Remember them in the system keychain").help("upload.remember");
            if ui.button("Forget saved keys").help("upload.forget").clicked() {
                self.upload.keys_note = match secrets::forget_archive_keys() {
                    Ok(()) => "Saved keys removed from the system keychain.".into(),
                    Err(e) => format!("Couldn't remove the saved keys: {e}."),
                };
                self.upload.keys = lma::Keys::default();
                self.upload.remember = false;
            }
        });
        if !self.upload.keys_note.is_empty() {
            ui.weak(&self.upload.keys_note);
        }

        ui.separator();
        help::section(
            ui,
            if ts { "Check the band isn't on the Live Music Archive" } else { "The band on the Live Music Archive" },
            "upload.band",
        );
        ui.horizontal(|ui| {
            let band = self.show.artist.trim().to_string();
            let looking = self.upload.band_rx.is_some();
            if ui
                .add_enabled(!band.is_empty() && !looking, egui::Button::new("Find the band"))
                .help("upload.band")
                .clicked()
            {
                let (tx, rx) = channel();
                self.upload.band_rx = Some(rx);
                self.upload.band_note = "Looking on archive.org…".into();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(taper_core::online::lookup_lma_band(&band).map_err(|e| e.to_string()));
                    ctx.request_repaint();
                });
            }
            if looking {
                ui.spinner();
            }
            if !ts {
                ui.label("Collection").help("upload.collection");
                ui.add(egui::TextEdit::singleline(&mut self.upload.collection).desired_width(160.0))
                    .help("upload.collection");
            }
            ui.label("Abbreviation").help("upload.abbr");
            ui.add(egui::TextEdit::singleline(&mut self.upload.abbr).desired_width(60.0)).help("upload.abbr");
        });
        if self.show.artist.trim().is_empty() {
            ui.weak("Fill in the artist on Show info first.");
        } else if !self.upload.band_note.is_empty() {
            ui.weak(&self.upload.band_note);
        }

        ui.separator();
        help::section(ui, "The item", "upload.item");
        let suggested = self.suggested_identifier();
        if !self.upload.identifier_edited {
            self.upload.identifier = suggested.clone();
        }
        ui.horizontal(|ui| {
            ui.label("Identifier").help("upload.identifier");
            if ui
                .add(egui::TextEdit::singleline(&mut self.upload.identifier).desired_width(320.0))
                .help("upload.identifier")
                .changed()
            {
                self.upload.identifier_edited = self.upload.identifier != suggested;
            }
            if self.upload.identifier_edited && ui.button("Suggest").help("upload.identifier").clicked() {
                self.upload.identifier_edited = false;
            }
        });
        let item = self.lma_item();
        egui::CollapsingHeader::new("Details sent with the files").id_salt("lma-meta").show(ui, |ui| {
            egui::Grid::new("lma-meta-grid").num_columns(2).striped(true).show(ui, |ui| {
                for (k, v) in item.metadata() {
                    ui.monospace(k);
                    ui.label(v);
                    ui.end_row();
                }
            });
            ui.weak("Change these on Show info.");
        });

        let folder = self.upload_folder();
        let mut problems = item.problems();
        if let Some((_, _, files, ..)) = &self.upload.scan {
            match files {
                Ok(f) => {
                    problems.extend(f.problems.iter().cloned());
                    for w in &f.warnings {
                        ui.colored_label(egui::Color32::from_rgb(220, 170, 60), w);
                    }
                    if !f.skipped.is_empty() {
                        ui.weak(format!(
                            "Left out: {}",
                            f.skipped.iter().map(|(p, _)| p.display().to_string()).collect::<Vec<_>>().join(", ")
                        ));
                    }
                }
                Err(e) => problems.push(e.clone()),
            }
        }
        if !self.upload.keys.complete() {
            problems.push("Enter your archive.org access and secret keys.".into());
        }
        if folder.is_none() {
            problems.push("Choose the show folder.".into());
        }
        ui.separator();
        ui.checkbox(
            &mut self.upload.allowed,
            if ts {
                "The band allows taping and sharing its shows, and these files are lossless and mine to share"
            } else {
                "The band allows its shows on the Live Music Archive, and these files are lossless and mine to share"
            },
        )
        .help("upload.allowed");
        for p in &problems {
            ui.colored_label(egui::Color32::LIGHT_RED, p);
        }
        ui.horizontal(|ui| {
            let ready = problems.is_empty() && self.upload.allowed && !self.busy();
            if ui.add_enabled(ready, egui::Button::new("Upload to archive.org")).help("upload.lma_run").clicked() {
                self.start_lma_upload(ctx);
            }
            if ui.button("Check folder again").help("upload.rescan").clicked() {
                if let Some(f) = &folder {
                    self.scan_upload_folder(f, true);
                }
            }
        });
    }

    fn start_lma_upload(&mut self, ctx: &egui::Context) {
        let (Some(folder), Some((_, _, Ok(files), ..))) = (self.upload_folder(), &self.upload.scan) else { return };
        let files = files.upload.clone();
        let keys = self.upload.keys.clone();
        if self.upload.remember {
            self.upload.keys_note = match secrets::save_archive_keys(&keys) {
                Ok(()) => "Keys saved in the system keychain.".into(),
                Err(e) => format!("Couldn't save the keys: {e}. They are used for this upload only."),
            };
        }
        let item = self.lma_item();
        self.start(ctx, "Upload to archive.org", move |r| {
            r.line(format!("Checking that {} is free on archive.org…", item.identifier));
            match lma::identifier_taken(&item.identifier) {
                Ok(false) => {}
                Ok(true) => {
                    r.line(format!(
                        "FAILED  archive.org already has an item named {}: change the identifier (add the taper \
                         or source, for example).",
                        item.identifier
                    ));
                    return false;
                }
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    return false;
                }
            }
            let res = lma::upload(
                &keys,
                &item,
                &folder,
                &files,
                |e| match e {
                    lma::Event::File(f) => r.line(format!("Uploading {}", f.display())),
                    lma::Event::Waiting(s) => r.line(format!("archive.org is busy: trying again in {s} seconds")),
                },
                |d, t| r.progress((d / 1024) as usize, (t / 1024).max(1) as usize),
                || !r.cancelled(),
            );
            match res {
                Ok(page) => {
                    r.line(format!(
                        "OK      uploaded {} files. The item appears at {page} once archive.org has processed it \
                         (minutes to hours).",
                        files.len()
                    ));
                    if item.destination == Destination::TapersSection {
                        r.line(
                            "        It starts in Community Audio; the LMA's admins move it into the Taper's Section \
                             (they go through new uploads once or twice a week)."
                                .to_string(),
                        );
                    }
                    true
                }
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    false
                }
            }
        });
    }

    fn copy_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Copies the show folder into another folder and checks every file afterwards. Pick your Dropbox, Google \
             Drive, Box or OneDrive folder and that service's app uploads it for you; or a NAS or drive.",
        );
        let clouds = self.upload.clouds.get_or_insert_with(upload::cloud_folders).clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Copy into:").help("upload.dest");
            ui.monospace(self.upload.dest.as_ref().map(|p| p.display().to_string()).unwrap_or("(choose)".into()));
            if ui.button("Choose…").help("upload.dest").clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.upload.dest = Some(d);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if clouds.is_empty() {
                ui.weak("No Dropbox, Google Drive, Box, OneDrive or iCloud Drive folder found on this computer.")
                    .help("upload.cloud");
            } else {
                ui.label("Cloud folders found:").help("upload.cloud");
                for c in &clouds {
                    if ui.button(&c.service).on_hover_text(c.path.display().to_string()).clicked() {
                        self.upload.dest = Some(c.path.clone());
                    }
                }
            }
        });
        ui.checkbox(&mut self.upload.overwrite, "Replace files already there").help("upload.overwrite");
        let folder = self.upload_folder();
        let ready = folder.is_some() && self.upload.dest.is_some() && !self.busy();
        if ui.add_enabled(ready, egui::Button::new("Copy the show folder")).help("upload.copy_run").clicked() {
            let (folder, dest, overwrite) = (folder.unwrap(), self.upload.dest.clone().unwrap(), self.upload.overwrite);
            self.start(ctx, "Copy", move |r| {
                match upload::copy_folder(
                    &folder,
                    &dest,
                    overwrite,
                    |d, t| r.progress((d / 1024) as usize, (t / 1024).max(1) as usize),
                    || !r.cancelled(),
                ) {
                    Ok(to) => {
                        r.line(format!("OK      copied and checked: {}", to.display()));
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

    fn upload_torrent_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label("Makes a .torrent of the show folder, saved next to it, for trackers such as etree's.");
        ui.horizontal(|ui| {
            ui.label("Trackers (one per line)").help("tools.trackers");
            ui.checkbox(&mut self.tools.private, "private").help("tools.private");
        });
        ui.add(egui::TextEdit::multiline(&mut self.tools.trackers).desired_rows(2).desired_width(f32::INFINITY))
            .help("tools.trackers");
        let folder = self.upload_folder();
        if ui
            .add_enabled(folder.is_some() && !self.busy(), egui::Button::new("Make .torrent"))
            .help("upload.torrent_run")
            .clicked()
        {
            self.start_torrent(folder.unwrap(), ctx);
        }
    }
}

/// Whether an LMA collection's title names this band (case, spaces and
/// punctuation aside): the look-up returns the closest collection even when
/// none is the band's own.
fn same_band(title: &str, band: &str) -> bool {
    let norm = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    !band.trim().is_empty() && norm(title) == norm(band)
}

/// "sbd", "matrix" or "aud" from the source chain, for the identifier.
fn source_tag(source: &str) -> &'static str {
    let s = source.to_ascii_lowercase();
    if s.contains("matrix") || s.contains("mtx") {
        "matrix"
    } else if s.contains("sbd") || s.contains("soundboard") || s.contains("board") {
        "sbd"
    } else if s.trim().is_empty() {
        ""
    } else {
        "aud"
    }
}

/// "flac16", "flac24"... from the folder's first lossless file.
fn format_tag(folder: &Path, files: &[PathBuf]) -> String {
    files
        .iter()
        .filter(|f| taper_core::util::has_ext(f, AUDIO_EXTENSIONS))
        .find_map(|f| {
            let p = folder.join(f);
            let i = audio::info(&p).ok()?;
            let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
            Some(format!("{ext}{}", i.format.bits_per_sample))
        })
        .unwrap_or_default()
}

fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} KB", b / 1e3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_tags() {
        assert_eq!(source_tag("Schoeps MK4 > Sound Devices MixPre-6"), "aud");
        assert_eq!(source_tag("SBD > DAT"), "sbd");
        assert_eq!(source_tag("Matrix of SBD + AUD"), "matrix");
        assert_eq!(source_tag(""), "");
        assert_eq!(human_size(1_500_000_000), "1.50 GB");
        assert!(same_band("King's X", "kings x"));
        assert!(!same_band("Grateful Dead", "Dead & Company"));
        assert!(!same_band("", " "));
    }
}

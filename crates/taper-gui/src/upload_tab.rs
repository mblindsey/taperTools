//! The Upload tab, after Render: share the folder Render made. Upload it to
//! archive.org (the Live Music Archive, or the Taper's Section for
//! taper-friendly bands without an LMA collection), copy it to another folder (a NAS, a drive, or a
//! Dropbox / Google Drive / Box / OneDrive / iCloud Drive / Proton Drive folder, which their apps then
//! upload), or make a .torrent of it.
//!
//! The archive.org keys live in the system keychain (see `secrets`), never
//! in a project or settings file, and never in the log.
//!
//! Show photos (a taper's phone pictures from the show) go into the show
//! folder first, converted and named as archive.org needs them
//! (`taper_core::upload::photos`), so every way of sharing carries them.
//!
//! archive.org doesn't screen uploads, so this tab keeps uploaders to the
//! Live Music Archive's rules (`taper_core::upload::policy`): the rules
//! must be read once (again when they change), the band's policy notes are
//! shown and checked against the show, and each upload confirms what
//! TaperBench can't check.

use std::sync::mpsc::{channel, Receiver};

use super::*;
use taper_core::online::{LmaBand, Recording};
use taper_core::upload::lma::{Destination, LmaCheck};
use taper_core::upload::{self, lma, photos, policy, CloudFolder};

/// A band look-up's answer, with the band it was for: the artist may have
/// changed (or another project opened) while it was out.
type BandLookup = (String, Result<Option<LmaBand>, String>);
/// What a look for other recordings of the show was for: destination,
/// collection, band and date.
type SameShowKey = (Destination, String, String, String);
type SameShow = (SameShowKey, Result<Vec<Recording>, String>);
/// A look at a folder's files for a destination: the folder, the
/// destination, the files sorted, the running time and the format tag.
type Scan = (PathBuf, Destination, Result<lma::Files, String>, String, String);

#[derive(Default)]
pub(crate) struct UploadState {
    /// The folder to share; `None` uses the one Render writes to.
    pub folder: Option<PathBuf>,
    /// The archive.org S3 keys, as typed or loaded from the keychain.
    pub(crate) keys: lma::Keys,
    pub(crate) keys_loaded: bool,
    /// Save the keys in the system keychain when uploading.
    remember: bool,
    keys_note: String,
    /// Live Music Archive or Taper's Section.
    pub(crate) destination: Destination,
    /// The item's identifier; follows the show's details until edited.
    identifier: String,
    identifier_edited: bool,
    /// Finish an earlier upload to this identifier: send only what the
    /// item is missing (or holds a different copy of).
    resume: bool,
    /// Recordings of the show already on archive.org, and for what.
    pub(crate) same_show: Option<SameShow>,
    same_show_rx: Option<Receiver<SameShow>>,
    /// The band's LMA collection and abbreviation.
    pub(crate) collection: String,
    pub(crate) abbr: String,
    pub(crate) band_note: String,
    pub(crate) band_rx: Option<Receiver<BandLookup>>,
    /// What the last look-up found, and for which artist: the Taper's
    /// Section is only for bands without an LMA collection.
    pub(crate) lma_check: (String, LmaCheck),
    /// The band's policy notes (its LMA collection's rights), from the
    /// look-up that found it.
    pub(crate) rights: String,
    /// The closest LMA collection when none is named exactly like the band.
    pub(crate) closest: Option<LmaBand>,
    /// Taper's Section: where the band's taping policy says it's allowed.
    pub(crate) policy_url: String,
    /// The statements ticked for this upload (see `lma::Item::confirmations`).
    pub(crate) confirmed: std::collections::BTreeSet<String>,
    /// The last look at a folder's files (for a destination), and its
    /// running time and format.
    scan: Option<Scan>,
    /// The folder's info file, from that look.
    info_txt: Option<String>,
    /// What to do in archive.org's web uploader, once opened.
    web_note: String,
    /// The band last looked up on the LMA by itself (Taper's Section).
    auto_looked: String,
    /// Copy: where to, and whether to replace files already there.
    pub(crate) dest: Option<PathBuf>,
    overwrite: bool,
    clouds: Option<Vec<CloudFolder>>,
    /// Show photos waiting to go into the show folder, and the one to show
    /// next to archive.org's player.
    pub(crate) photos: Vec<PathBuf>,
    pub(crate) photo_cover: Option<usize>,
    /// Keep a photo's location and full size (off: removed and shrunk).
    keep_location: bool,
    full_size: bool,
    /// Look at the folder again once the photos job ends.
    photos_rescan: bool,
    /// Open the Show photos section (photos were just added).
    open_photos: bool,
    /// The upload folder's files as the last look found them (name, size,
    /// time changed), to tell at upload time that they changed since.
    snapshot: Vec<(PathBuf, u64, Option<std::time::SystemTime>)>,
    /// Where the **Upload** button sends the show folder.
    pub(crate) send_to: SendTo,
    /// Whether the chosen destination has all it needs, as its section
    /// found when it was last drawn: the **Upload** button's state.
    pub(crate) ready: bool,
}

/// Where the Upload tab's main button sends the show folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SendTo {
    /// archive.org: the Live Music Archive or the Taper's Section.
    #[default]
    Archive,
    /// Copy into another folder: a NAS, a drive, or a cloud service's folder.
    Folder,
    /// Make a .torrent of it, next to it.
    Torrent,
}

impl SendTo {
    pub(crate) const ALL: [SendTo; 3] = [SendTo::Archive, SendTo::Folder, SendTo::Torrent];

    /// The choice's name on the tab.
    pub(crate) fn label(self) -> &'static str {
        match self {
            SendTo::Archive => "archive.org",
            SendTo::Folder => "A folder, drive or cloud folder",
            SendTo::Torrent => "A .torrent",
        }
    }

    /// What the Upload button does, said beside it.
    pub(crate) fn does(self) -> &'static str {
        match self {
            SendTo::Archive => "Uploads the show folder to archive.org",
            SendTo::Folder => "Copies the show folder into the folder you chose and checks every file",
            SendTo::Torrent => "Makes a .torrent of the show folder, next to it",
        }
    }
}

impl UploadState {
    /// Forget everything about the show uploaded before: its folder, band
    /// look-up, identifier, confirmations and photos. Kept: the keys, and
    /// where and how files are sent. Called when another project opens,
    /// so nothing of one show (a band's collection, an identifier, ticked
    /// confirmations) carries over to the next.
    pub(crate) fn new_show(&mut self) {
        let old = std::mem::take(self);
        *self = UploadState {
            keys: old.keys,
            keys_loaded: old.keys_loaded,
            remember: old.remember,
            keys_note: old.keys_note,
            send_to: old.send_to,
            dest: old.dest,
            clouds: old.clouds,
            keep_location: old.keep_location,
            full_size: old.full_size,
            ..Default::default()
        };
    }
}

/// A folder's files with their size and time changed (see
/// `UploadState::snapshot`).
fn snapshot(folder: &Path, files: &[PathBuf]) -> Vec<(PathBuf, u64, Option<std::time::SystemTime>)> {
    files
        .iter()
        .map(|f| {
            let m = std::fs::metadata(folder.join(f)).ok();
            (f.clone(), m.as_ref().map_or(0, |m| m.len()), m.and_then(|m| m.modified().ok()))
        })
        .collect()
}

impl App {
    /// The folder the Upload tab works on: the one chosen, or the one
    /// Render writes to once it exists.
    fn upload_folder(&self) -> Option<PathBuf> {
        self.upload.folder.clone().or_else(|| self.render_folder().filter(|f| f.is_dir()))
    }

    pub(crate) fn upload_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Found again below; stays off if the tab stops early.
        self.upload.ready = false;
        help::heading(ui, "Upload", "tab.upload");
        ui.label(
            "Share the finished show folder. Upload it to archive.org (the Live Music Archive or the Taper's \
             Section), copy it to another folder (a NAS, a USB drive, or your Dropbox, Google Drive, Box, OneDrive, iCloud Drive or Proton Drive folder), or make a .torrent of it.",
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
        let rescan = self.upload.photos_rescan && !self.busy();
        if rescan {
            self.upload.photos_rescan = false;
        }
        self.scan_upload_folder(&folder, rescan);
        if let Some((_, _, Ok(files), runtime, _)) = &self.upload.scan {
            ui.weak(format!(
                "{} files, {}, running time {runtime}",
                files.upload.len() + files.skipped.len(),
                human_size(upload::total_size(&folder, &files.upload))
            ));
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("upload").auto_shrink(false).show(ui, |ui| {
            let open_photos = std::mem::take(&mut self.upload.open_photos);
            // Show photos go into the folder whichever way it's sent; the
            // section opens when photos are added.
            egui::CollapsingHeader::new(crate::typography::section("Show photos"))
                .id_salt("upload.photos")
                .open(open_photos.then_some(true))
                .show(ui, |ui| self.photos_section(ui, ctx))
                .header_response
                .help("upload.photos");
            ui.add_space(6.0);
            help::section(ui, "Send to", "upload.send_to");
            ui.horizontal_wrapped(|ui| {
                for s in SendTo::ALL {
                    ui.radio_value(&mut self.upload.send_to, s, s.label()).help("upload.send_to");
                }
            });
            ui.separator();
            // Only the chosen destination's settings: the Upload button at
            // the bottom right sends the folder there.
            let (title, key, f): (&str, &str, ToolSection) = match self.upload.send_to {
                SendTo::Archive => {
                    ("archive.org: Live Music Archive or Taper's Section", "upload.lma", App::lma_section)
                }
                SendTo::Folder => ("Copy to a folder, drive or cloud folder", "upload.copy", App::copy_section),
                SendTo::Torrent => ("Torrent", "upload.torrent", App::upload_torrent_section),
            };
            help::section(ui, title, key);
            f(self, ui, ctx);
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak("WeTransfer closed its public API, so TaperBench can't send to it directly: copy the folder,")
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
        self.upload.snapshot = files.as_ref().map(|f| snapshot(folder, &f.upload)).unwrap_or_default();
        let (runtime, format) = match &files {
            Ok(f) => (lma::runtime(folder, &f.upload), format_tag(folder, &f.upload)),
            Err(_) => (String::new(), String::new()),
        };
        // The folder's info file (named after the folder, as Render writes
        // it), read once per look.
        self.upload.info_txt = files.as_ref().ok().and_then(|f| {
            let txt = lma::info_file(folder, &f.upload)?;
            std::fs::read_to_string(folder.join(txt)).ok()
        });
        self.upload.scan = Some((folder.to_path_buf(), dest, files, runtime, format));
    }

    /// The archive.org item these details make.
    pub(crate) fn lma_item(&self) -> lma::Item {
        let info = self.show.info(self.current_profile(), &[], Default::default());
        let runtime = self.upload.scan.as_ref().map(|s| s.3.clone()).unwrap_or_default();
        // The LMA check holds only for the artist it was made for.
        let lma_check = match &self.upload.lma_check {
            (band, check) if band == self.show.artist.trim() => check.clone(),
            _ => LmaCheck::NotChecked,
        };
        let rights = if matches!(lma_check, LmaCheck::OnLma(_)) { self.upload.rights.clone() } else { String::new() };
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
            rights,
            policy_url: self.upload.policy_url.trim().to_string(),
            extra_subjects: self.store.upload_subjects.clone(),
            same_show: match self.same_show_now() {
                Some(Ok(list)) => list.clone(),
                _ => Vec::new(),
            },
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
        let info = self.show.info(self.current_profile(), &[], Default::default());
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

    /// Look `band` up on the Live Music Archive in the background.
    fn start_band_lookup(&mut self, ctx: &egui::Context, band: String) {
        // Tests never go online: they set what was found themselves.
        #[cfg(test)]
        {
            let _ = (ctx, band);
            return;
        }
        #[allow(unreachable_code)]
        let (tx, rx) = channel();
        self.upload.band_rx = Some(rx);
        self.upload.band_note = "Looking on archive.org…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let found = taper_core::online::lookup_lma_band(&band).map_err(|e| e.to_string());
            let _ = tx.send((band, found));
            ctx.request_repaint();
        });
    }

    fn poll_band(&mut self) {
        let Some(rx) = &self.upload.band_rx else { return };
        let Ok((asked, res)) = rx.try_recv() else { return };
        self.upload.band_rx = None;
        let band = self.show.artist.trim().to_string();
        if asked != band {
            // For a band no longer on Show info: dropped, and the band
            // there now is looked up afresh.
            self.upload.band_note.clear();
            self.upload.auto_looked.clear();
            return;
        }
        // A new look-up: confirm everything again.
        self.upload.confirmed.clear();
        self.upload.closest = None;
        self.upload.collection.clear();
        self.upload.rights.clear();
        match res {
            Ok(Some(b)) if same_band(&b.title, &band) => {
                self.upload.band_note =
                    format!("Found on the Live Music Archive: {} (collection {}).", b.title, b.collection);
                self.use_lma_band(band, b);
            }
            Ok(Some(b)) => {
                self.upload.band_note = format!(
                    "No collection named {band} on the Live Music Archive; the closest is {} (collection {}). If \
                     that is this band under another name, click Use it; otherwise the band has no LMA collection, \
                     so the show goes to the Taper's Section.",
                    b.title, b.collection
                );
                // Only a match keeps a band out of the Taper's Section, and
                // only a match (or the person's word) gives the LMA
                // collection.
                self.upload.lma_check = (band, LmaCheck::NotOnLma);
                self.upload.destination = Destination::TapersSection;
                self.upload.closest = Some(b);
            }
            Ok(None) => {
                self.upload.band_note = "This band has no Live Music Archive collection, so the show goes to the \
                                         Taper's Section, the LMA's place for taper-friendly bands without one."
                    .into();
                self.upload.lma_check = (band, LmaCheck::NotOnLma);
                self.upload.destination = Destination::TapersSection;
            }
            Err(e) => self.upload.band_note = format!("Lookup failed: {e}"),
        }
    }

    /// Take a found LMA collection as the band's.
    fn use_lma_band(&mut self, band: String, b: LmaBand) {
        self.upload.lma_check = (band, LmaCheck::OnLma(b.collection.clone()));
        // A band with an LMA collection goes there, under its rules.
        self.upload.destination = Destination::Lma;
        self.upload.collection = b.collection;
        self.upload.rights = b.rights;
        self.upload.closest = None;
        self.upload.confirmed.clear();
        if let Some(a) = b.abbreviation {
            self.upload.abbr = a;
        }
    }

    /// archive.org's rules: open, with a box to tick, until the current
    /// version has been read; folded away afterwards.
    fn archive_rules(&mut self, ui: &mut egui::Ui) {
        let read = self.store.upload_rules_read >= policy::RULES_VERSION;
        let show = |ui: &mut egui::Ui| {
            ui.label(
                "archive.org doesn't check uploads before they go up: it trusts uploaders to follow these rules, and \
                 its volunteers take down what breaks them. A band can withdraw its permission for everyone, or \
                 send takedown notices, when its wishes are ignored.",
            );
            for r in policy::RULES {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("{}.", r.title)).strong());
                    ui.label(r.text);
                });
            }
            ui.horizontal_wrapped(|ui| {
                for (name, url) in policy::RULES_LINKS {
                    ui.hyperlink_to(*name, *url);
                }
            });
        };
        if read {
            egui::CollapsingHeader::new("archive.org's rules (read)")
                .id_salt("lma-rules")
                .show(ui, show)
                .header_response
                .help("upload.rules");
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            help::section(ui, "Read archive.org's rules first", "upload.rules");
            show(ui);
            let mut tick = false;
            if ui.checkbox(&mut tick, "I've read these rules and will follow them").help("upload.rules").changed() {
                self.store.upload_rules_read = policy::RULES_VERSION;
                let _ = self.store.save();
            }
        });
    }

    /// The band's policy notes from its LMA collection, with its flags
    /// spelled out.
    fn policy_notes(&self, ui: &mut egui::Ui, item: &lma::Item) {
        let LmaCheck::OnLma(c) = &item.lma_check else { return };
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(format!("{}'s policy notes", item.band)).strong()).help("upload.policy");
            ui.hyperlink_to("open the collection's page", format!("https://archive.org/details/{c}"));
        });
        let flags = policy::flags(&item.rights);
        for f in &flags {
            ui.colored_label(crate::theme::warn(ui), format!("{f}: {}", policy::flag_meaning(f)));
        }
        if item.rights.trim().is_empty() {
            ui.weak("The collection has no policy notes: check its page before uploading.");
        } else {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("lma-rights").max_height(140.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(item.rights.trim());
                });
            });
        }
    }

    /// What to look for other recordings of: once the band is looked up and
    /// the show has a date. A band changed since its lookup gives nothing
    /// until it is looked up again, so the search always follows a lookup
    /// of the band shown, never an edit alone.
    pub(crate) fn same_show_key(&self) -> Option<SameShowKey> {
        let band = self.show.artist.trim().to_string();
        let (checked_for, check) = &self.upload.lma_check;
        if band.is_empty() || *checked_for != band {
            return None;
        }
        let date = self.show.info(self.current_profile(), &[], Default::default()).date?;
        // The Taper's Section doesn't depend on the band's LMA collection:
        // its recordings are looked for by band and date.
        let collection = match (self.upload.destination, check) {
            (Destination::TapersSection, LmaCheck::NotOnLma) => String::new(),
            (Destination::Lma, LmaCheck::OnLma(c)) if *c == self.upload.collection => c.clone(),
            _ => return None,
        };
        Some((self.upload.destination, collection, band, date.long()))
    }

    /// Look for other recordings of the show when what to look for changes.
    fn check_same_show(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.upload.same_show_rx {
            if let Ok(found) = rx.try_recv() {
                self.upload.same_show = Some(found);
                self.upload.same_show_rx = None;
            }
        }
        let Some(key) = self.same_show_key() else { return };
        let looked = self.upload.same_show.as_ref().is_some_and(|(k, _)| *k == key);
        if looked || self.upload.same_show_rx.is_some() {
            return;
        }
        // Tests never go online: nothing found, unless a test set a list.
        #[cfg(test)]
        {
            let _ = ctx;
            self.upload.same_show = Some((key, Ok(Vec::new())));
            return;
        }
        #[allow(unreachable_code)]
        let (tx, rx) = channel();
        self.upload.same_show_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (_, collection, band, date) = &key;
            let found = taper_core::naming::ShowDate::parse(date).ok_or_else(|| "bad date".to_string()).and_then(|d| {
                let c = Some(collection.as_str()).filter(|c| !c.is_empty());
                taper_core::online::recordings_of(c, band, d).map_err(|e| e.to_string())
            });
            let _ = tx.send((key, found));
            ctx.request_repaint();
        });
    }

    /// The recordings already there, for the current show (empty while
    /// looking or when the look failed).
    fn same_show_now(&self) -> Option<&Result<Vec<Recording>, String>> {
        let key = self.same_show_key()?;
        self.upload.same_show.as_ref().filter(|(k, _)| *k == key).map(|(_, r)| r)
    }

    /// Other recordings of the show already on archive.org, with links.
    fn same_show_list(&self, ui: &mut egui::Ui) {
        let Some(found) = self.same_show_now() else {
            if self.same_show_key().is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Looking for other recordings of this show on archive.org…");
                });
            }
            return;
        };
        let id = self.upload.identifier.trim();
        match found {
            Err(e) => {
                ui.colored_label(
                    crate::theme::warn(ui),
                    format!("Couldn't look for other recordings of this show ({e}): check the band's page."),
                );
            }
            Ok(list) => {
                let others: Vec<&Recording> = list.iter().filter(|r| r.identifier != id).collect();
                if others.is_empty() {
                    ui.weak("No other recordings of this show on archive.org yet.").help("upload.same_show");
                    return;
                }
                ui.label(
                    egui::RichText::new(format!("Already on archive.org from this show ({})", others.len())).strong(),
                )
                .help("upload.same_show");
                for r in others {
                    ui.horizontal_wrapped(|ui| {
                        ui.hyperlink_to(&r.identifier, format!("https://archive.org/details/{}", r.identifier));
                        let mut what = r.source.clone();
                        if !r.taper.is_empty() {
                            what = format!("{what} (taper: {})", r.taper);
                        }
                        if !what.trim().is_empty() {
                            ui.weak(what);
                        }
                    });
                }
            }
        }
    }

    fn lma_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.archive_rules(ui);
        self.poll_band();
        self.check_same_show(ctx);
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
        // Where the show goes follows from the band, not a choice: a band
        // with an LMA collection goes there (under its policy notes; a show
        // they keep off the LMA can't go to the Taper's Section either),
        // and one without goes to the Taper's Section.
        ui.horizontal_wrapped(|ui| {
            ui.label("Upload to").help("upload.destination");
            let band = self.show.artist.trim();
            match &self.upload.lma_check {
                (b, LmaCheck::OnLma(c)) if b == band => {
                    ui.strong(Destination::Lma.name()).help("upload.destination");
                    ui.weak(format!("(the band's collection, {c})"));
                }
                (b, LmaCheck::NotOnLma) if b == band => {
                    ui.strong(Destination::TapersSection.name()).help("upload.destination");
                    ui.weak("(the band has no Live Music Archive collection)");
                }
                _ => {
                    ui.weak("decided once TaperBench has looked the band up on the Live Music Archive")
                        .help("upload.destination");
                }
            }
        });
        let ts = self.upload.destination == Destination::TapersSection;
        if let Some(folder) = self.upload_folder() {
            // The file checks differ between the two.
            self.scan_upload_folder(&folder, false);
        }

        help::section(ui, "Your archive.org keys", "upload.keys");
        egui::Grid::new("lma-keys").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            let l = ui.label("Access key").help("upload.keys");
            ui.add(egui::TextEdit::singleline(&mut self.upload.keys.access).desired_width(220.0))
                .labelled_by(l.id)
                .help("upload.keys");
            ui.end_row();
            let l = ui.label("Secret key").help("upload.keys");
            ui.add(egui::TextEdit::singleline(&mut self.upload.keys.secret).password(true).desired_width(220.0))
                .labelled_by(l.id)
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
        // Look the band up by itself, once per band (Find the band tries
        // again): whether it has an LMA collection decides where the show
        // goes, and the uploader may not know it has one.
        let band_now = self.show.artist.trim().to_string();
        if !band_now.is_empty()
            && self.upload.lma_check.0 != band_now
            && self.upload.band_rx.is_none()
            && self.upload.auto_looked != band_now
        {
            self.upload.auto_looked = band_now.clone();
            self.start_band_lookup(ctx, band_now);
        }
        ui.horizontal(|ui| {
            let band = self.show.artist.trim().to_string();
            let looking = self.upload.band_rx.is_some();
            if ui
                .add_enabled(!band.is_empty() && !looking, egui::Button::new("Find the band"))
                .help("upload.band")
                .clicked()
            {
                self.start_band_lookup(ctx, band);
            }
            if looking {
                ui.spinner();
            }
            if !ts {
                ui.label("Collection").help("upload.collection");
                if self.upload.collection.is_empty() {
                    ui.weak("(find the band)").help("upload.collection");
                } else {
                    ui.monospace(&self.upload.collection).help("upload.collection");
                }
            }
            let l = ui.label("Abbreviation").help("upload.abbr");
            ui.add(egui::TextEdit::singleline(&mut self.upload.abbr).desired_width(60.0))
                .labelled_by(l.id)
                .help("upload.abbr");
        });
        if self.show.artist.trim().is_empty() {
            ui.weak("Fill in the artist on Show info first.");
        } else if !self.upload.band_note.is_empty() {
            ui.weak(&self.upload.band_note);
        }
        if let Some(b) = self.upload.closest.clone() {
            if ui.button(format!("Use {}: it's the same band", b.title)).help("upload.collection").clicked() {
                self.upload.band_note = format!("Using {} (collection {}).", b.title, b.collection);
                self.use_lma_band(self.show.artist.trim().to_string(), b);
            }
        }
        if ts {
            ui.horizontal(|ui| {
                let l = ui.label("Band's taping policy").help("upload.policy_url");
                ui.add(
                    egui::TextEdit::singleline(&mut self.upload.policy_url)
                        .hint_text("link to where the band allows taping and sharing")
                        .desired_width(360.0),
                )
                .labelled_by(l.id)
                .help("upload.policy_url");
            });
        } else {
            let item = self.lma_item();
            self.policy_notes(ui, &item);
        }
        self.same_show_list(ui);

        ui.separator();
        help::section(ui, "The item", "upload.item");
        let suggested = self.suggested_identifier();
        if !self.upload.identifier_edited {
            self.upload.identifier = suggested.clone();
        }
        ui.horizontal(|ui| {
            let l = ui.label("Identifier").help("upload.identifier");
            if ui
                .add(egui::TextEdit::singleline(&mut self.upload.identifier).desired_width(320.0))
                .labelled_by(l.id)
                .help("upload.identifier")
                .changed()
            {
                self.upload.identifier_edited = self.upload.identifier != suggested;
                self.upload.resume = false;
            }
            if self.upload.identifier_edited && ui.button("Suggest").help("upload.identifier").clicked() {
                self.upload.identifier_edited = false;
            }
        });
        ui.horizontal(|ui| {
            let l = ui.label("More subjects").help("upload.subjects");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.store.upload_subjects)
                        .hint_text("tags, separated by semicolons: Team Kansasouri; bluegrass")
                        .desired_width(360.0),
                )
                .labelled_by(l.id)
                .help("upload.subjects")
                .lost_focus()
            {
                // Kept for the next show.
                let _ = self.store.save();
            }
        });
        ui.checkbox(&mut self.upload.resume, "Finish my earlier upload with this identifier").help("upload.resume");
        let item = self.lma_item();
        egui::CollapsingHeader::new("Details sent with the files").id_salt("lma-meta").show(ui, |ui| {
            let metadata = item.metadata();
            egui::Grid::new("lma-meta-grid").num_columns(2).striped(true).show(ui, |ui| {
                for (k, v) in &metadata {
                    ui.monospace(k);
                    ui.label(v);
                    ui.end_row();
                }
            });
            let (_, long) = lma::split_metadata(&metadata);
            if !long.is_empty() {
                let mut fields: Vec<&str> = long.iter().map(|(k, _)| k.as_str()).collect();
                fields.dedup();
                ui.weak(format!(
                    "The {} {} too long to go with the files: TaperBench writes {} to the item once the files are \
                     in.",
                    fields.join(" and "),
                    if fields.len() == 1 { "is" } else { "are" },
                    if fields.len() == 1 { "it" } else { "them" },
                ));
            }
            ui.weak("Change these on Show info.");
        });

        let folder = self.upload_folder();
        let mut problems = item.problems();
        if let Some((_, _, files, ..)) = &self.upload.scan {
            match files {
                Ok(f) => {
                    problems.extend(f.problems.iter().cloned());
                    for w in &f.warnings {
                        ui.colored_label(crate::theme::warn(ui), w);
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
        // archive.org's own web uploader (Taper's Section) needs no keys:
        // every other check applies to it.
        let web_ready = problems.is_empty() && folder.is_some();
        const NO_KEYS: &str = "Enter your archive.org access and secret keys.";
        if !self.upload.keys.complete() {
            problems.push(NO_KEYS.into());
        }
        if folder.is_none() {
            problems.push("Choose the show folder.".into());
        }
        if self.same_show_key().is_some() && self.same_show_now().is_none() {
            problems.push("Wait a moment: TaperBench is looking for other recordings of this show.".into());
        }
        let rules_read = self.store.upload_rules_read >= policy::RULES_VERSION;
        if !rules_read {
            problems.push("Read archive.org's rules at the top of this section first.".into());
        }
        ui.separator();
        help::section(ui, "Before uploading, confirm", "upload.allowed");
        let confirmations = item.confirmations();
        for c in &confirmations {
            let mut on = self.upload.confirmed.contains(c);
            if ui.checkbox(&mut on, c.as_str()).help("upload.allowed").changed() {
                if on {
                    self.upload.confirmed.insert(c.clone());
                } else {
                    self.upload.confirmed.remove(c);
                }
            }
        }
        let all_confirmed = confirmations.iter().all(|c| self.upload.confirmed.contains(c));
        for p in &problems {
            ui.colored_label(crate::theme::error(ui), p);
        }
        let ready = problems.is_empty() && all_confirmed && !self.busy();
        self.upload.ready = ready;
        ui.horizontal_wrapped(|ui| {
            if ts {
                let web_ready = web_ready && problems.iter().all(|p| p == NO_KEYS) && all_confirmed && !self.busy();
                if ui
                    .add_enabled(web_ready, egui::Button::new("Open archive.org's uploader"))
                    .help("upload.web_uploader")
                    .clicked()
                {
                    let (url, description_left_out) = lma::web_uploader_url(&item);
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                    self.upload.confirmed.clear();
                    self.upload.web_note = if description_left_out {
                        ctx.copy_text(item.info_text.clone());
                        "archive.org's uploader is open with the details filled in. Drop the folder's files on it, \
                         paste the info file (copied to the clipboard) into Description, check the details and \
                         click Upload and Create Your Item."
                            .into()
                    } else {
                        "archive.org's uploader is open with the details filled in. Drop the folder's files on it, \
                         check the details and click Upload and Create Your Item."
                            .into()
                    };
                }
            }
            // Changing an uploaded item's details goes through the same
            // checks and confirmations as uploading it.
            if ui
                .add_enabled(ready, egui::Button::new("Update details on archive.org"))
                .help("upload.update_details")
                .clicked()
            {
                self.start_details_update(ctx);
            }
            let can_check = !self.upload.identifier.trim().is_empty() && folder.is_some() && !self.busy();
            if ui.add_enabled(can_check, egui::Button::new("Check on archive.org")).help("upload.check").clicked() {
                self.start_item_check(ctx);
            }
            if ui.button("Check folder again").help("upload.rescan").clicked() {
                if let Some(f) = &folder {
                    self.scan_upload_folder(f, true);
                }
            }
        });
        if ts && !self.upload.web_note.is_empty() {
            ui.weak(&self.upload.web_note);
        }
    }

    /// Look at the upload folder again just before sending it: if its
    /// files or info file changed since the look the confirmations were
    /// given on (a file added, removed or replaced, the description
    /// edited), nothing is sent, and they are asked for again. True when
    /// nothing changed.
    fn folder_unchanged_since_confirmed(&mut self, folder: &Path) -> bool {
        let before = (self.upload.snapshot.clone(), self.upload.info_txt.clone());
        self.scan_upload_folder(folder, true);
        if before == (self.upload.snapshot.clone(), self.upload.info_txt.clone()) {
            return true;
        }
        self.upload.confirmed.clear();
        self.status = "The show folder changed since you looked at it (its files or info file): check it again on \
                       Upload and confirm, then upload."
            .into();
        false
    }

    fn start_lma_upload(&mut self, ctx: &egui::Context) {
        let Some(folder) = self.upload_folder() else { return };
        if !self.folder_unchanged_since_confirmed(&folder) {
            return;
        }
        let (Some(folder), Some((_, _, Ok(files), ..))) = (Some(folder), &self.upload.scan) else { return };
        let files = files.upload.clone();
        let keys = self.upload.keys.clone();
        if self.upload.remember {
            self.upload.keys_note = match secrets::save_archive_keys(&keys) {
                Ok(()) => "Keys saved in the system keychain.".into(),
                Err(e) => format!("Couldn't save the keys: {e}. They are used for this upload only."),
            };
        }
        let item = self.lma_item();
        let resume = self.upload.resume;
        // Each upload is confirmed on its own.
        self.upload.confirmed.clear();
        self.start(ctx, "Upload to archive.org", move |r| {
            if item.destination == Destination::Lma {
                r.line(format!("Reading {}'s policy notes on archive.org again…", item.band));
                match taper_core::online::collection_rights(&item.collection) {
                    Ok(now) if taper_core::online::same_rights(&now, &item.rights) => {}
                    Ok(_) => {
                        r.line(format!(
                            "FAILED  {}'s policy notes on archive.org have changed since you looked them up. Click \
                             Find the band again and read them before uploading.",
                            item.band
                        ));
                        return false;
                    }
                    Err(e) => {
                        r.line(format!("FAILED  couldn't read the band's policy notes: {e}"));
                        return false;
                    }
                }
            }
            let mut files = files;
            if resume {
                r.line(format!("Reading what archive.org already has of {}…", item.identifier));
                match lma::item_files(&item.identifier) {
                    Ok(None) => r.line("        No such item yet: uploading everything.".to_string()),
                    Ok(Some(archived)) => {
                        match lma::files_in_progress(&keys, &item.identifier) {
                            Ok(0) => {}
                            Ok(n) => {
                                r.line(format!(
                                    "FAILED  archive.org is still taking in {n} file{} of this item, so its file \
                                     list isn't complete yet. Try again once it's done: \
                                     https://archive.org/history/{}",
                                    if n == 1 { "" } else { "s" },
                                    item.identifier
                                ));
                                return false;
                            }
                            Err(e) => {
                                r.line(format!("FAILED  {e}"));
                                return false;
                            }
                        }
                        r.line("Comparing the folder's MD5s with archive.org's…".to_string());
                        let plan = match lma::plan_resume(&folder, &files, &archived, || !r.cancelled()) {
                            Ok(p) => p,
                            Err(e) => {
                                r.line(format!("FAILED  {e}"));
                                return false;
                            }
                        };
                        r.line(format!("        {} already there with the same MD5", plan.already.len()));
                        for f in &plan.replace {
                            r.line(format!(
                                "        {} differs on archive.org: sending it again (the old copy stays in the \
                                 item's history)",
                                f.display()
                            ));
                        }
                        if !plan.only_archived.is_empty() {
                            r.line(format!(
                                "        On archive.org but not in the folder (left alone): {}",
                                plan.only_archived.join(", ")
                            ));
                        }
                        if plan.send.is_empty() {
                            r.line(format!(
                                "OK      nothing to send: archive.org has every file. \
                                 https://archive.org/details/{}",
                                item.identifier
                            ));
                            return true;
                        }
                        files = plan.send;
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        return false;
                    }
                }
            } else {
                r.line(format!("Checking that {} is free on archive.org…", item.identifier));
                match lma::identifier_taken(&item.identifier) {
                    Ok(false) => {}
                    Ok(true) => {
                        r.line(format!(
                            "FAILED  archive.org already has an item named {}: change the identifier (add the \
                             taper or source, for example). If it's your own upload that didn't finish, tick \
                             Finish my earlier upload and upload again.",
                            item.identifier
                        ));
                        return false;
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        return false;
                    }
                }
            }
            let res = lma::upload(
                &keys,
                &item,
                &folder,
                &files,
                |e| match e {
                    lma::Event::Checking(f) => {
                        r.line(format!("Reading {} for its MD5", f.display()));
                        r.stage(format!("Reading {} for its MD5", f.display()));
                    }
                    lma::Event::File(f) => {
                        r.line(format!("Uploading {}", f.display()));
                        r.stage(format!("Uploading {}", f.display()));
                    }
                    lma::Event::Waiting(s) => r.line(format!("archive.org is busy: trying again in {s} seconds")),
                    lma::Event::Details(fields) => {
                        let what = fields.join(" and ");
                        r.line(format!("Writing the {what} (too long to send with the files)"));
                        r.stage(format!("Writing the {what}"));
                    }
                    lma::Event::DetailsLater(why) => r.line(format!(
                        "WARNING the files are in, but archive.org didn't take the long details yet ({why}). Once \
                         the item shows up, press Update details on archive.org to write them."
                    )),
                },
                |d, t| r.bytes(d, t),
                || !r.cancelled(),
            );
            match res {
                Ok(page) => {
                    r.line(format!(
                        "OK      uploaded {} files. The item appears at {page} once archive.org has processed it \
                         (minutes to hours): Check on archive.org then compares it with the folder.",
                        files.len()
                    ));
                    if item.destination == Destination::TapersSection {
                        r.line(
                            "        It starts in Community Audio; the LMA's admins move it into the Taper's Section \
                             (they go through new uploads tagged taperssection once or twice a week). Questions \
                             about it: write to LMA@archive.org with the item's address."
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

    /// Bring an uploaded item's details (Show info) up to date on archive.org.
    fn start_details_update(&mut self, ctx: &egui::Context) {
        let keys = self.upload.keys.clone();
        let item = self.lma_item();
        self.upload.confirmed.clear();
        self.start(ctx, "Update details on archive.org", move |r| {
            let id = item.identifier.clone();
            r.line(format!("Reading {id}'s details on archive.org…"));
            let current = match lma::item_metadata(&id) {
                Ok(Some(m)) => m,
                Ok(None) => {
                    r.line(format!("FAILED  archive.org has no item {id}: upload it first."));
                    return false;
                }
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    return false;
                }
            };
            let changes = lma::changes(&current, &item);
            if changes.is_empty() {
                r.line("OK      archive.org already has these details: nothing to change.".to_string());
                return true;
            }
            let short = |s: &str| {
                let one = s.replace('\n', " / ");
                if one.chars().count() > 80 {
                    format!("{}…", one.chars().take(80).collect::<String>())
                } else {
                    one
                }
            };
            for (field, old, new) in &changes {
                let old = match old {
                    Some(serde_json::Value::String(s)) => short(s),
                    Some(v) => short(&v.to_string()),
                    None => "(none)".into(),
                };
                r.line(format!("        {field}: {old}  →  {}", short(new)));
            }
            match lma::update_metadata(&keys, &id, &changes) {
                Ok(task) => {
                    r.line(format!(
                        "OK      {} detail{} updated{}. https://archive.org/details/{id}",
                        changes.len(),
                        if changes.len() == 1 { "" } else { "s" },
                        task.map(|t| format!(" (archive.org task {t})")).unwrap_or_default()
                    ));
                    true
                }
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    false
                }
            }
        });
    }

    /// Compare the item on archive.org with the folder, and say where
    /// archive.org's work on it stands.
    fn start_item_check(&mut self, ctx: &egui::Context) {
        let (Some(folder), Some((_, _, Ok(files), ..))) = (self.upload_folder(), &self.upload.scan) else { return };
        let files = files.upload.clone();
        let keys = self.upload.keys.clone();
        let id = self.upload.identifier.trim().to_string();
        self.start(ctx, "Check on archive.org", move |r| {
            r.line(format!("Reading {id} on archive.org and the folder's MD5s…"));
            let check = match lma::check_item(&keys, &id, &folder, &files, || !r.cancelled()) {
                Ok(Some(c)) => c,
                Ok(None) => {
                    r.line(format!(
                        "FAILED  archive.org has no item {id} (yet): a new upload takes a few minutes to appear."
                    ));
                    return false;
                }
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    return false;
                }
            };
            r.line(format!("        {} of {} files on archive.org with the same MD5", check.same.len(), files.len()));
            for f in &check.missing {
                r.line(format!("        missing: {}", f.display()));
            }
            for f in &check.different {
                r.line(format!("        different on archive.org (MD5): {}", f.display()));
            }
            if !check.only_archived.is_empty() {
                r.line(format!("        on archive.org only: {}", check.only_archived.join(", ")));
            }
            if !keys.complete() {
                r.line("        Enter your S3 keys to see archive.org's tasks on the item too.".to_string());
            }
            for t in check.tasks.iter().filter(|t| t.state != lma::TaskState::Done) {
                let state = match t.state {
                    lma::TaskState::Queued => "waiting",
                    lma::TaskState::Running => "running",
                    lma::TaskState::Paused => "paused by archive.org",
                    lma::TaskState::Failed => "FAILED",
                    lma::TaskState::Done => "done",
                };
                r.line(format!("        task {}: {} ({state})", t.id, t.what()));
            }
            r.line(format!("        Progress and logs: https://archive.org/history/{id}"));
            match lma::item_views(&id) {
                Ok(Some(v)) => r.line(format!(
                    "        Views and downloads: {} all time, {} in the last 30 days, {} in the last 7",
                    v.all_time, v.last_30_days, v.last_7_days
                )),
                Ok(None) => {
                    r.line("        Views and downloads: no figures yet (archive.org counts them daily)".to_string())
                }
                // The counts are a nicety: the check stands without them.
                Err(e) => r.line(format!("        Views and downloads: couldn't read them ({e})")),
            }
            let failed = check.failed();
            if !failed.is_empty() {
                r.line(format!(
                    "FAILED  {} of archive.org's tasks on the item failed; its staff usually fix these. If it stays \
                     red for days, write to info@archive.org with the item's address.",
                    failed.len()
                ));
                false
            } else if !check.complete() {
                r.line(
                    "FAILED  archive.org doesn't have every file as it is in the folder: tick Finish my earlier \
                     upload and upload again (wait first if archive.org is still taking files in)."
                        .to_string(),
                );
                false
            } else if check.busy() {
                r.line("OK      every file is there; archive.org is still working on the item.".to_string());
                true
            } else {
                r.line(format!(
                    "OK      every file is there, matching the folder{}. https://archive.org/details/{id}",
                    if check.derived() { ", and the MP3s are made" } else { "" }
                ));
                true
            }
        });
    }

    /// Add photos waiting to go into the show folder (from the file dialog
    /// or dropped on the window), leaving out ones already listed.
    pub(crate) fn add_upload_photos(&mut self, paths: Vec<PathBuf>) {
        for p in paths {
            if !self.upload.photos.contains(&p) {
                self.upload.photos.push(p);
            }
        }
        if self.upload.photo_cover.is_none() && !self.upload.photos.is_empty() {
            self.upload.photo_cover = Some(0);
        }
        self.upload.open_photos = true;
    }

    /// Photos from the show: picked or dropped, then converted and put in
    /// the show folder with names archive.org shows well.
    /// The name photos added to `folder` take: that of a cover already
    /// there (`wgb2026-12-09_cover.jpg`), else the name Render gives the
    /// info file when it's the render's folder, else the folder's name.
    fn upload_photo_base(&self, folder: &Path) -> String {
        let cover = std::fs::read_dir(folder).ok().and_then(|rd| {
            let mut found: Vec<String> = rd
                .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                .filter_map(|n| {
                    let (stem, ext) = n.rsplit_once('.')?;
                    let base = stem.strip_suffix("_cover")?;
                    (photos::SHOWN_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) && !base.is_empty())
                        .then(|| base.to_string())
                })
                .collect();
            found.sort();
            found.into_iter().next()
        });
        let base = cover.unwrap_or_else(|| {
            if self.render_folder().as_deref() == Some(folder) {
                self.photo_base()
            } else {
                folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            }
        });
        photos::safe_base(&base)
    }

    fn photos_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Photos you add on Show info › Photos go into the show folder when you render. Add more here, for a show \
             rendered before or one TaperBench didn't render: JPEG and HEIC straight from your phone are both fine. \
             They go into the show folder as JPEGs, so the archive.org upload, a copy and a torrent all carry them, \
             and archive.org shows one next to its player.",
        );
        ui.horizontal(|ui| {
            if ui.button("Add photos…").help("upload.photos").clicked() {
                if let Some(picked) = rfd::FileDialog::new()
                    .add_filter("Photos (JPEG, HEIC, PNG, GIF)", photos::PHOTO_EXTENSIONS)
                    .pick_files()
                {
                    self.add_upload_photos(picked);
                }
            }
            ui.weak("or drop them on this window");
        });
        let mut remove = None;
        if !self.upload.photos.is_empty() {
            egui::Grid::new("upload-photos").num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                for (i, p) in self.upload.photos.iter().enumerate() {
                    if ui.radio(self.upload.photo_cover == Some(i), "Next to the player").help("upload.cover").clicked()
                    {
                        self.upload.photo_cover = Some(i);
                    }
                    let size = std::fs::metadata(p).map(|m| human_size(m.len())).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label(p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
                            .on_hover_text(p.display().to_string());
                        ui.weak(size);
                    });
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
        }
        if let Some(i) = remove {
            self.upload.photos.remove(i);
            self.upload.photo_cover = match self.upload.photo_cover {
                Some(c) if c == i => (!self.upload.photos.is_empty()).then_some(0),
                Some(c) if c > i => Some(c - 1),
                c => c,
            };
        }
        let mut remove_location = !self.upload.keep_location;
        if ui
            .checkbox(&mut remove_location, "Remove where each photo was taken (its GPS position)")
            .help("upload.photo_location")
            .changed()
        {
            self.upload.keep_location = !remove_location;
        }
        let mut shrink = !self.upload.full_size;
        if ui
            .checkbox(
                &mut shrink,
                format!("Shrink large photos to {} pixels, as the Live Music Archive asks", photos::MAX_SIDE),
            )
            .help("upload.photo_shrink")
            .changed()
        {
            self.upload.full_size = !shrink;
        }
        let folder = self.upload_folder();
        let base = folder.as_deref().map(|f| self.upload_photo_base(f)).unwrap_or_else(|| "show".into());
        ui.weak(format!(
            "They're named {base}_cover.jpg (the one next to the player) and {base}_photo01.jpg, {base}_photo02.jpg \
             and on."
        ));
        let ready = folder.is_some() && !self.upload.photos.is_empty() && !self.busy();
        if ui
            .add_enabled(ready, egui::Button::new("Put the photos in the show folder"))
            .help("upload.photos_run")
            .clicked()
        {
            let folder = folder.clone().unwrap();
            let list = std::mem::take(&mut self.upload.photos);
            let cover = self.upload.photo_cover.take();
            let options =
                photos::Options { remove_location: !self.upload.keep_location, shrink: !self.upload.full_size };
            self.upload.photos_rescan = true;
            self.start(ctx, "Show photos", move |r| {
                match photos::add(&folder, &base, &list, cover, options, |d, t| r.files(d, t), || !r.cancelled()) {
                    Ok(added) => {
                        for a in added {
                            let mut note = format!("{} × {}, {}", a.width, a.height, human_size(a.bytes));
                            if a.location_removed {
                                note.push_str(", location removed");
                            } else if a.location_kept {
                                note.push_str(", location kept");
                            }
                            r.line(format!(
                                "OK      {} ← {} ({note})",
                                a.name,
                                a.from.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
                            ));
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
        if let Some((_, _, Ok(f), ..)) = &self.upload.scan {
            match &f.player_picture {
                Some(p) => {
                    ui.label(format!(
                        "archive.org will show {} next to its player (the first picture by name) and make the \
                         item's thumbnail from it.",
                        p.display()
                    ))
                    .help("upload.cover");
                }
                None => {
                    ui.weak("No pictures in the show folder yet.");
                }
            }
        }
    }

    fn copy_section(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        ui.label(
            "Copies the show folder into another folder and checks every file afterwards. Pick your Dropbox, Google \
             Drive, Box, OneDrive, iCloud Drive or Proton Drive folder and that service's app uploads it for you; or \
             a NAS or drive.",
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
                ui.weak("No Dropbox, Google Drive, Box, OneDrive, iCloud Drive or Proton Drive folder found on this computer.")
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
        self.upload.ready = folder.is_some() && self.upload.dest.is_some() && !self.busy();
    }

    /// Copies the show folder into the chosen folder, then checks every file.
    fn start_copy(&mut self, ctx: &egui::Context) {
        let (Some(folder), Some(dest)) = (self.upload_folder(), self.upload.dest.clone()) else { return };
        let overwrite = self.upload.overwrite;
        self.start(ctx, "Copy", move |r| {
            match upload::copy_folder(&folder, &dest, overwrite, |d, t| r.bytes(d, t), || !r.cancelled()) {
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

    /// The Upload button: sends the show folder where **Send to** says.
    pub(crate) fn run_upload(&mut self, ctx: &egui::Context) {
        if !self.upload.ready {
            return;
        }
        match self.upload.send_to {
            SendTo::Archive => self.start_lma_upload(ctx),
            SendTo::Folder => self.start_copy(ctx),
            SendTo::Torrent => {
                if let Some(f) = self.upload_folder() {
                    self.start_torrent(f, ctx);
                }
            }
        }
    }

    fn upload_torrent_section(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        ui.label("Makes a .torrent of the show folder, saved next to it, for trackers such as etree's.");
        let l = ui
            .horizontal(|ui| {
                let l = ui.label("Trackers (one per line)").help("tools.trackers");
                ui.checkbox(&mut self.tools.private, "private").help("tools.private");
                l
            })
            .inner;
        ui.add(egui::TextEdit::multiline(&mut self.tools.trackers).desired_rows(2).desired_width(f32::INFINITY))
            .labelled_by(l.id)
            .help("tools.trackers");
        self.upload.ready = self.upload_folder().is_some() && !self.busy();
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

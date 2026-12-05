//! The Show info tab: who recorded it (saved profiles), what the show was
//! (artist, date, venue...), the setlist, and a preview of the info file.
//! Nothing here writes files: Render writes the info file and the tags
//! from these details.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use super::*;
use taper_core::infofile::{ShowInfo, TrackInfo};
use taper_core::online::Setlist;

/// A setlist found online, or why not.
type Lookup = Result<Setlist, String>;

#[derive(Default)]
pub(crate) struct ShowState {
    pub artist: String,
    /// Album title for the tags; empty uses "date venue".
    pub album: String,
    pub date: String,
    pub venue: String,
    pub city: String,
    pub genre: String,
    pub source: String,
    pub lineage: String,
    pub taper: String,
    pub transfer: String,
    /// Info file notes (one per line); also the tags' comment.
    pub notes: String,
    pub cover: Option<PathBuf>,
    /// A setlist page to read instead of looking the show up.
    pub setlist_url: String,
    /// The songs, one per line (" >" at the end for a segue). Filled from
    /// the lookup when there is one; the person can type or fix it.
    pub setlist_text: String,
    /// Add " >" to songs that go straight into the next one.
    pub segues: bool,
    /// Where the setlist came from (site and page), for the info file.
    pub setlist_site: String,
    pub setlist_page: String,
    /// What the lookup found or what went wrong.
    pub setlist_note: String,
    /// The last setlist found, to redo the text when "segues" changes.
    found: Vec<(String, bool)>,
    /// The text as last filled from `found`, to tell whether it was edited.
    filled: String,
    rx: Option<Receiver<Lookup>>,
}

fn fill_empty(field: &mut String, v: Option<String>) {
    if field.trim().is_empty() {
        if let Some(v) = v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            *field = v;
        }
    }
}

fn opt(v: &str) -> Option<String> {
    let t = v.trim();
    (!t.is_empty()).then(|| t.to_string())
}

impl ShowState {
    /// A copy of the details (not the lookup in progress), for a job.
    pub fn clone_for_info(&self) -> ShowState {
        let mut s = ShowState::default();
        s.artist.clone_from(&self.artist);
        s.album.clone_from(&self.album);
        s.date.clone_from(&self.date);
        s.venue.clone_from(&self.venue);
        s.city.clone_from(&self.city);
        s.source.clone_from(&self.source);
        s.lineage.clone_from(&self.lineage);
        s.taper.clone_from(&self.taper);
        s.transfer.clone_from(&self.transfer);
        s.notes.clone_from(&self.notes);
        s.setlist_site.clone_from(&self.setlist_site);
        s.setlist_page.clone_from(&self.setlist_page);
        s
    }

    /// Fill empty fields from a recording's tags, or the date from a
    /// taper-style file or folder name.
    pub fn prefill(&mut self, path: &Path) {
        let tags = taper_core::tags::read(path).unwrap_or_default();
        let extra = |k: &str| tags.extra.iter().find(|(kk, _)| kk.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
        fill_empty(&mut self.artist, tags.album_artist.clone().or(tags.artist.clone()));
        fill_empty(&mut self.album, tags.album.clone());
        fill_empty(&mut self.genre, tags.genre.clone());
        fill_empty(&mut self.venue, extra("VENUE"));
        fill_empty(&mut self.city, extra("LOCATION"));
        let named = [path.file_stem(), path.parent().and_then(|p| p.file_name())]
            .into_iter()
            .flatten()
            .find_map(|n| taper_core::naming::parse(&n.to_string_lossy()).and_then(|(s, _)| s.date));
        let date = tags.date.as_deref().and_then(ShowDate::parse).or(named).map(|d| d.long());
        fill_empty(&mut self.date, date);
    }

    /// The setlist's songs, as the split names use them.
    pub fn songs(&self) -> Vec<String> {
        self.setlist_text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
    }

    fn songs_text(&self) -> String {
        self.found
            .iter()
            .map(|(name, segue)| if *segue && self.segues { format!("{name} >") } else { name.clone() })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Turn segue marks on or off in a setlist that hasn't been edited.
    pub fn redo_segues(&mut self) {
        if !self.found.is_empty() && self.setlist_text == self.filled {
            self.setlist_text = self.songs_text();
            self.filled = self.setlist_text.clone();
        }
    }

    pub fn looking(&self) -> bool {
        self.rx.is_some()
    }

    /// Look the setlist up in the background: the link when there is one,
    /// otherwise by artist and date.
    pub fn start_setlist(&mut self, keys: taper_core::setlists::Keys, ctx: &egui::Context) {
        let url = self.setlist_url.trim().to_string();
        let artist = self.artist.trim().to_string();
        let date = ShowDate::parse(self.date.trim());
        if url.is_empty() && (artist.is_empty() || date.is_none()) {
            self.setlist_note = "Fill in the artist and the date (or paste the show's setlist link) first.".into();
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.setlist_note = "Looking up the setlist…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let opts = taper_core::setlists::Options { keys, ..Default::default() };
            let res = if url.is_empty() {
                match taper_core::setlists::lookup(&opts, &artist, date.unwrap()) {
                    Ok((Some(s), _)) => Ok(s),
                    Ok((None, report)) => Err(format!(
                        "No setlist found online{}. Type the songs below, one per line.",
                        if report.lines.is_empty() { String::new() } else { format!(" ({})", report.lines.join("; ")) }
                    )),
                    Err(e) => Err(format!("Setlist lookup failed: {e}. Type the songs below, one per line.")),
                }
            } else {
                taper_core::setlists::from_url(&opts, &url).map(|(s, _)| s).map_err(|e| e.to_string())
            };
            let _ = tx.send(res);
            ctx.request_repaint();
        });
    }

    /// Take a finished lookup: fill the setlist and any empty details.
    pub fn poll_setlist(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(Ok(s)) => {
                self.rx = None;
                self.found =
                    s.sets.iter().flat_map(|set| set.songs.iter().map(|g| (g.name.clone(), g.segue))).collect();
                if self.setlist_text.trim().is_empty() || self.setlist_text == self.filled {
                    self.setlist_text = self.songs_text();
                    self.filled = self.setlist_text.clone();
                }
                fill_empty(&mut self.artist, Some(s.artist.clone()));
                fill_empty(&mut self.date, Some(s.date.long()));
                fill_empty(&mut self.venue, s.venue.clone());
                fill_empty(&mut self.city, s.city.clone());
                fill_empty(&mut self.notes, Some(taper_core::infofile::setlist_notes(&s).join("\n")));
                self.setlist_site = if s.source.is_empty() { "setlist.fm".into() } else { s.source.clone() };
                self.setlist_page = s.url.clone();
                self.setlist_note = format!(
                    "{} songs from {}{}. Check them and fix anything below.",
                    self.found.len(),
                    self.setlist_site,
                    if s.guessed { " (read from the page as best it could)" } else { "" }
                );
            }
            Ok(Err(e)) => {
                self.rx = None;
                self.setlist_note = e;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.rx = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// The album title for the tags: as typed, or "date venue".
    pub fn album_title(&self) -> Option<String> {
        opt(&self.album).or_else(|| opt(&format!("{} {}", self.date.trim(), self.venue.trim())))
    }

    /// The show's info: these details, a profile filling the gaps, and the
    /// tracks as (title, seconds).
    pub fn info(
        &self,
        profile: Option<&taper_core::profile::Profile>,
        tracks: &[(String, f64)],
        format: Option<String>,
    ) -> ShowInfo {
        let mut info = ShowInfo {
            artist: opt(&self.artist),
            date: ShowDate::parse(self.date.trim()),
            venue: opt(&self.venue),
            city: opt(&self.city),
            source: opt(&self.source),
            lineage: opt(&self.lineage),
            taper: opt(&self.taper),
            transfer: opt(&self.transfer),
            format,
            notes: self.notes.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect(),
            setlist_url: opt(&self.setlist_page),
            setlist_source: opt(&self.setlist_page).and(opt(&self.setlist_site)),
            ..Default::default()
        };
        if let Some(p) = profile {
            info.apply_profile(p);
        }
        info.tracks = tracks
            .iter()
            .enumerate()
            .map(|(i, (title, secs))| {
                let t = title.trim();
                let (title, segue) = match t.strip_suffix('>') {
                    Some(rest) => (rest.trim_end().trim_end_matches('-').trim_end(), true),
                    None => (t, false),
                };
                TrackInfo { track: i as u32 + 1, title: opt(title), segue, seconds: *secs, ..Default::default() }
            })
            .collect();
        info
    }

    /// Tags every rendered track shares (titles and numbers are added per track).
    pub fn tags(&self, profile: Option<&taper_core::profile::Profile>) -> TagSet {
        let mut t = TagSet {
            artist: opt(&self.artist),
            album_artist: opt(&self.artist),
            album: self.album_title(),
            date: opt(&self.date),
            genre: opt(&self.genre),
            comment: opt(&self.notes),
            ..Default::default()
        };
        let from_profile = |v: &str, p: Option<&Option<String>>| opt(v).or_else(|| p.cloned().flatten());
        for (k, v) in [
            ("VENUE", opt(&self.venue)),
            ("LOCATION", opt(&self.city)),
            ("SOURCE", from_profile(&self.source, profile.map(|p| &p.source))),
            ("LINEAGE", from_profile(&self.lineage, profile.map(|p| &p.lineage))),
            ("TAPER", from_profile(&self.taper, profile.map(|p| &p.taper))),
        ] {
            if let Some(v) = v {
                t.extra.push((k.into(), v));
            }
        }
        t
    }
}

impl App {
    pub(crate) fn current_profile(&self) -> Option<&taper_core::profile::Profile> {
        self.selected_profile.as_deref().and_then(|n| self.store.get(n))
    }

    pub(crate) fn show_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        help::heading(ui, "Show info", "tab.show");
        ui.label(
            "Details for the info file and the tags. Nothing is written here: Render writes them with the tracks. \
             Empty fields are left out, so fill in what you know.",
        );
        self.show.poll_setlist();
        egui::ScrollArea::vertical().id_salt("show").auto_shrink(false).show(ui, |ui| {
            help::section(ui, "Taper profile", "show.profile");
            ui.horizontal(|ui| {
                ui.label("Use profile").help("show.profile");
                let current = self.selected_profile.clone().unwrap_or_else(|| "(none)".into());
                egui::ComboBox::from_id_salt("show-profile")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.selected_profile, None, "(none)");
                        for p in &self.store.profiles {
                            ui.selectable_value(&mut self.selected_profile, Some(p.name.clone()), &p.name);
                        }
                    })
                    .response
                    .help("show.profile");
                ui.weak("fills Source, Lineage and Taper when they're empty, and adds its notes");
            });
            egui::CollapsingHeader::new("Edit profiles")
                .id_salt("profiles")
                .show(ui, |ui| self.profiles_editor(ui))
                .header_response
                .help("tab.profiles");

            ui.separator();
            help::section(ui, "The show", "show.details");
            let keys = taper_core::setlists::Keys::from_profile(self.current_profile());
            let profile = self.current_profile().cloned();
            let s = &mut self.show;
            let hint = |v: &Option<String>| v.clone().unwrap_or_default();
            egui::Grid::new("show-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                field(ui, "Artist", "show.artist", &mut s.artist);
                ui.label("Date").help("show.date");
                ui.add(egui::TextEdit::singleline(&mut s.date).hint_text("yyyy-mm-dd").desired_width(f32::INFINITY))
                    .help("show.date");
                ui.end_row();
                field(ui, "Venue", "show.venue", &mut s.venue);
                field(ui, "City", "show.city", &mut s.city);
                ui.label("Album title").help("show.album");
                let album_hint = format!("{} {}", s.date.trim(), s.venue.trim());
                ui.add(
                    egui::TextEdit::singleline(&mut s.album)
                        .hint_text(album_hint.trim().to_string())
                        .desired_width(f32::INFINITY),
                )
                .help("show.album");
                ui.end_row();
                field(ui, "Genre", "show.genre", &mut s.genre);
                let p = profile.as_ref();
                for (label, key, v, h) in [
                    ("Source", "show.source", &mut s.source, p.map(|p| hint(&p.source))),
                    ("Lineage", "show.lineage", &mut s.lineage, p.map(|p| hint(&p.lineage))),
                    ("Taper", "show.taper", &mut s.taper, p.map(|p| hint(&p.taper))),
                    ("Transfer by", "show.transfer", &mut s.transfer, p.map(|p| hint(&p.transfer))),
                ] {
                    ui.label(label).help(key);
                    ui.add(egui::TextEdit::singleline(v).hint_text(h.unwrap_or_default()).desired_width(f32::INFINITY))
                        .help(key);
                    ui.end_row();
                }
                ui.label("Notes").help("show.notes");
                ui.add(egui::TextEdit::multiline(&mut s.notes).desired_rows(3).desired_width(f32::INFINITY))
                    .help("show.notes");
                ui.end_row();
                ui.label("Album art").help("show.cover");
                ui.horizontal(|ui| {
                    ui.monospace(s.cover.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "none".into()));
                    if ui.button("Choose…").help("show.cover").clicked() {
                        if let Some(p) =
                            rfd::FileDialog::new().add_filter("Images", &["jpg", "jpeg", "png", "gif"]).pick_file()
                        {
                            s.cover = Some(p);
                        }
                    }
                    if s.cover.is_some() && ui.button("Remove").clicked() {
                        s.cover = None;
                    }
                });
                ui.end_row();
            });

            ui.separator();
            help::section(ui, "Setlist", "show.setlist");
            ui.horizontal_wrapped(|ui| {
                let looking = s.looking();
                if ui.add_enabled(!looking, egui::Button::new("Look up the setlist")).help("show.lookup").clicked() {
                    s.start_setlist(keys.clone(), ctx);
                }
                if looking {
                    ui.spinner();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut s.setlist_url)
                        .hint_text("or paste the show's setlist link")
                        .desired_width(300.0),
                )
                .help("show.setlist_url");
                if ui.checkbox(&mut s.segues, "mark segues >").help("show.segues").changed() {
                    s.redo_segues();
                }
            });
            if !s.setlist_note.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(&s.setlist_note).weak()).wrap());
            }
            ui.add(
                egui::TextEdit::multiline(&mut s.setlist_text)
                    .hint_text("One song per line. End a line with > when the song goes straight into the next.")
                    .desired_rows(6)
                    .desired_width(f32::INFINITY),
            )
            .help("show.songs");
            ui.weak("The Editor's split list names your tracks from these songs (its Fill names button).");

            ui.separator();
            help::section(ui, "Info file preview", "show.preview");
            ui.weak("What Render writes as the info file, with the track list from your splits in the Editor.");
            let mut text = self.info_preview();
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(12)
                    .interactive(false),
            )
            .help("show.preview");
        });
    }

    /// The info file as Render would write it now.
    pub(crate) fn info_preview(&self) -> String {
        let tracks = self.editor.planned_tracks();
        self.show.info(self.current_profile(), &tracks, self.render.format_line(self.editor.source_format())).render()
    }

    pub(crate) fn profiles_editor(&mut self, ui: &mut egui::Ui) {
        ui.label("Saved details that fill in info files and tags. Keep as many as you like (one per rig, say). Stored on this computer only.");
        ui.horizontal_wrapped(|ui| {
            for p in self.store.profiles.clone() {
                if ui.selectable_label(self.profile_edit.name == p.name, &p.name).help("profiles.pick").clicked() {
                    self.profile_edit = p;
                }
            }
            if ui.button("New").help("profiles.new").clicked() {
                self.profile_edit = Profile { name: "new profile".into(), ..Default::default() };
            }
        });
        let p = &mut self.profile_edit;
        let o = |v: &mut Option<String>| v.get_or_insert_with(String::new).clone();
        let mut taper = o(&mut p.taper);
        let mut email = o(&mut p.email);
        let mut source = o(&mut p.source);
        let mut lineage = o(&mut p.lineage);
        let mut transfer = o(&mut p.transfer);
        let mut notes = o(&mut p.notes);
        let mut key = o(&mut p.setlistfm_key);
        let mut pnet_key = o(&mut p.phishnet_key);
        let mut folder_tags = p.folder_tags.join(",");
        egui::Grid::new("prof").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            field(ui, "Profile name", "profiles.name", &mut p.name);
            field(ui, "Taper (name or handle)", "profiles.taper", &mut taper);
            field(ui, "Email", "profiles.email", &mut email);
            field(ui, "Source (recording chain)", "profiles.source", &mut source);
            field(ui, "Lineage (transfer chain)", "profiles.lineage", &mut lineage);
            field(ui, "Transfer by", "profiles.transfer", &mut transfer);
            field(ui, "Notes", "profiles.notes", &mut notes);
            field(ui, "Folder tags (e.g. aud,schoeps)", "profiles.folder_tags", &mut folder_tags);
            ui.label("setlist.fm API key").help("profiles.setlistfm_key");
            ui.add(egui::TextEdit::singleline(&mut key).password(true).desired_width(f32::INFINITY))
                .help("profiles.setlistfm_key");
            ui.end_row();
            ui.label("phish.net API key").help("profiles.phishnet_key");
            ui.add(egui::TextEdit::singleline(&mut pnet_key).password(true).desired_width(f32::INFINITY))
                .help("profiles.phishnet_key");
            ui.end_row();
        });
        ui.horizontal(|ui| {
            ui.hyperlink_to("Get a free setlist.fm API key", "https://api.setlist.fm");
            ui.hyperlink_to("Get a free phish.net API key", "https://api.phish.net/keys");
        });
        p.taper = opt(&taper);
        p.email = opt(&email);
        p.source = opt(&source);
        p.lineage = opt(&lineage);
        p.transfer = opt(&transfer);
        p.notes = opt(&notes);
        p.setlistfm_key = opt(&key);
        p.phishnet_key = opt(&pnet_key);
        p.folder_tags = folder_tags.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        ui.horizontal(|ui| {
            if ui.button("Save profile").help("profiles.save").clicked() && !self.profile_edit.name.trim().is_empty() {
                self.store.upsert(self.profile_edit.clone());
                if self.store.profiles.len() == 1 {
                    self.store.default = Some(self.profile_edit.name.clone());
                }
                if self.selected_profile.is_none() {
                    self.selected_profile = Some(self.profile_edit.name.clone());
                }
                self.status = match self.store.save() {
                    Ok(()) => format!("Saved profile {}", self.profile_edit.name),
                    Err(e) => format!("Could not save: {e}"),
                };
            }
            if ui.button("Make default").help("profiles.default").clicked() {
                self.store.default = Some(self.profile_edit.name.clone());
                let _ = self.store.save();
            }
            if ui.button("Delete").help("profiles.delete").clicked() {
                let name = self.profile_edit.name.clone();
                self.store.remove(&name);
                let _ = self.store.save();
                if self.selected_profile.as_deref() == Some(name.as_str()) {
                    self.selected_profile = None;
                }
                self.profile_edit = Profile::default();
            }
        });
    }
}

//! Show info › Setlist › My setlist sources: the user's own setlist sites,
//! kept in a plain text file (`setlist-sources.txt`) in a folder they choose
//! (see `taper_core::setlists::user`). Edit them as a list here, as the
//! file's text here, or in any text editor: the file is read again when it
//! changes on disk.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;
use taper_core::naming::ShowDate;
use taper_core::setlists::user::{self, SourcesFile, UserKind, UserSource};

use crate::help::HelpExt;

/// The sources editor's state.
#[derive(Default)]
pub(crate) struct SourcesState {
    /// The sources as last read or edited.
    pub file: SourcesFile,
    /// The file's text, for editing it as text.
    text: String,
    /// Edit as text rather than as a list.
    as_text: bool,
    /// Changed here and not saved yet.
    dirty: bool,
    /// The file and its modified time when last read, to notice edits made
    /// in another program.
    seen: Option<(PathBuf, Option<SystemTime>)>,
    /// When the file was last looked at: at most once a second, not on
    /// every frame (finding it reads TaperTools' settings from disk).
    checked: Option<Instant>,
    /// What the last action did.
    pub status: String,
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Open a file or folder with the system's own app: the default text editor
/// for the sources file, the file manager for a folder. Windows' programs go
/// by their full path (see `taper_core::util::windows_dir`).
pub(crate) fn open_with_system(path: &Path, text_editor: bool) -> std::io::Result<()> {
    use std::process::Command;
    let mut c = if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/open");
        if text_editor {
            c.arg("-t");
        }
        c
    } else if cfg!(windows) {
        let windows = taper_core::util::windows_dir();
        if text_editor {
            Command::new(windows.join("System32").join("notepad.exe"))
        } else {
            Command::new(windows.join("explorer.exe"))
        }
    } else {
        Command::new("xdg-open")
    };
    c.arg(path).spawn().map(|_| ())
}

impl SourcesState {
    /// Read the file again when it's new to us or changed on disk, unless
    /// there are unsaved edits here.
    pub fn refresh(&mut self) {
        let now = Instant::now();
        let recent = self.checked.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1));
        if (self.seen.is_some() && recent) || self.dirty {
            return;
        }
        self.checked = Some(now);
        let Ok(path) = user::path() else { return };
        let m = modified(&path);
        let same = self.seen.as_ref().is_some_and(|(p, t)| *p == path && *t == m);
        if same || self.dirty {
            return;
        }
        // Until there's a file, the starter list TaperTools comes with.
        self.text = user::load_text();
        self.file = user::parse(&self.text);
        if self.seen.is_some() {
            self.status = format!("Read {} again", path.display());
        }
        self.seen = Some((path, m));
    }

    fn reload(&mut self) {
        self.dirty = false;
        self.seen = None;
        self.checked = None;
        self.refresh();
    }

    fn save(&mut self) {
        // The text box is what's saved when editing as text; otherwise the
        // list, written out.
        let text = if self.as_text { self.text.clone() } else { user::to_text(&self.file) };
        match user::save_text(&text) {
            Ok(p) => {
                self.status = format!("Saved {}", p.display());
                self.dirty = false;
                self.text = text;
                self.file = user::parse(&self.text);
                self.seen = Some((p.clone(), modified(&p)));
            }
            Err(e) => self.status = format!("Could not save: {e}"),
        }
    }

    /// The user's link sources for this artist, with the page to open for
    /// the show.
    pub fn links_for(&self, artist: &str, date: Option<ShowDate>) -> Vec<(String, String)> {
        if artist.trim().is_empty() {
            return Vec::new();
        }
        self.file
            .sources
            .iter()
            .filter(|s| s.enabled && s.kind == UserKind::Link && s.covers(artist))
            .filter_map(|s| Some((s.name.clone(), s.open_link(artist, date)?)))
            .collect()
    }

    /// The "My setlist sources" panel.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.refresh();
        let path = self.seen.as_ref().map(|(p, _)| p.clone()).or_else(|| user::path().ok());
        ui.horizontal_wrapped(|ui| {
            ui.label("Kept in").help("show.sources_folder");
            match &path {
                Some(p) => ui.monospace(p.display().to_string()),
                None => ui.weak("(no settings folder)"),
            };
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose folder…").help("show.sources_folder").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.status = match user::set_folder(Some(&dir)) {
                        // A folder with a sources file already: use it as it
                        // is. Otherwise start one there with what's here.
                        Ok(()) if dir.join(user::FILE_NAME).exists() => {
                            self.reload();
                            format!("Using {}", dir.join(user::FILE_NAME).display())
                        }
                        Ok(()) => {
                            self.dirty = true;
                            self.save();
                            self.status.clone()
                        }
                        Err(e) => format!("Could not change the folder: {e}"),
                    };
                }
            }
            if ui.button("Use the settings folder").help("show.sources_folder").clicked() {
                self.status = match user::set_folder(None) {
                    Ok(()) => {
                        self.reload();
                        "Using the sources file in TaperTools' settings folder".into()
                    }
                    Err(e) => format!("Could not change the folder: {e}"),
                };
            }
            if let Some(p) = &path {
                if ui.button("Open in text editor").help("show.sources_open").clicked() {
                    if !p.exists() {
                        self.dirty = true;
                        self.save();
                    }
                    if let Err(e) = open_with_system(p, true) {
                        self.status = format!("Could not open it: {e}");
                    }
                }
                if let Some(dir) = p.parent() {
                    if ui.button("Show folder").help("show.sources_open").clicked() {
                        if let Err(e) = open_with_system(dir, false) {
                            self.status = format!("Could not open the folder: {e}");
                        }
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            let before = self.as_text;
            ui.selectable_value(&mut self.as_text, false, "List").help("show.sources_edit");
            ui.selectable_value(&mut self.as_text, true, "Text").help("show.sources_edit");
            if before != self.as_text {
                // Carry the edits across.
                if self.as_text {
                    self.text = user::to_text(&self.file);
                } else {
                    self.file = user::parse(&self.text);
                }
            }
            ui.separator();
            if ui.add_enabled(self.dirty, egui::Button::new("Save")).help("show.sources_save").clicked() {
                self.save();
            }
            if ui.add_enabled(self.dirty, egui::Button::new("Undo changes")).help("show.sources_save").clicked() {
                self.reload();
                self.status = "Back to the saved file".into();
            }
        });
        if self.as_text {
            let r = ui.add(
                egui::TextEdit::multiline(&mut self.text).code_editor().desired_rows(14).desired_width(f32::INFINITY),
            );
            if r.changed() {
                self.dirty = true;
                self.file = user::parse(&self.text);
            }
        } else {
            self.list_ui(ui);
        }
        for p in &self.file.problems {
            ui.colored_label(ui.visuals().warn_fg_color, format!("Check: {p}"));
        }
        if !self.status.is_empty() {
            ui.weak(&self.status);
        }
    }

    fn list_ui(&mut self, ui: &mut egui::Ui) {
        let mut remove = None;
        let mut changed = false;
        for (i, s) in self.file.sources.iter_mut().enumerate() {
            let title = if s.name.trim().is_empty() { "(new source)".to_string() } else { s.name.clone() };
            egui::CollapsingHeader::new(if s.enabled { title } else { format!("{title} (off)") })
                .id_salt(("user-source", i))
                .default_open(s.name.trim().is_empty())
                .show(ui, |ui| {
                    changed |= source_ui(ui, s, i);
                    if ui.button("Remove this source").clicked() {
                        remove = Some(i);
                    }
                });
        }
        if let Some(i) = remove {
            self.file.sources.remove(i);
            changed = true;
        }
        if ui.button("Add a source").help("show.sources_add").clicked() {
            self.file.sources.push(UserSource::default());
            changed = true;
        }
        egui::CollapsingHeader::new("Built-in sources").id_salt("builtin-sources").show(ui, |ui| {
            ui.weak("Untick a site not to ask it.");
            for b in taper_core::setlists::sources() {
                let mut on = !self.file.is_turned_off(b.id);
                let covers = if b.artists.is_empty() { "any artist".to_string() } else { b.artists.join(", ") };
                let label = format!("{} ({})", b.name, covers);
                if ui.checkbox(&mut on, label).help("show.sources_builtin").changed() {
                    self.file.set_turned_off(b.id, !on);
                    changed = true;
                }
            }
        });
        if changed {
            self.dirty = true;
            self.file.problems = user::parse(&user::to_text(&self.file)).problems;
        }
    }
}

/// One source's fields. Returns whether anything changed.
fn source_ui(ui: &mut egui::Ui, s: &mut UserSource, i: usize) -> bool {
    let mut changed = false;
    egui::Grid::new(("user-source-grid", i)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        fn line(ui: &mut egui::Ui, label: &str, key: &str, v: &mut String, hint: &str) -> bool {
            ui.label(label).help(key);
            let c = ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(420.0)).help(key).changed();
            ui.end_row();
            c
        }
        changed |= line(ui, "Name", "show.sources_add", &mut s.name, "Everyday Companion");
        let mut artists = s.artists.join(", ");
        ui.label("Artists").help("show.sources_artists");
        if ui
            .add(egui::TextEdit::singleline(&mut artists).hint_text("empty: any artist").desired_width(420.0))
            .help("show.sources_artists")
            .changed()
        {
            s.artists = artists.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect();
            changed = true;
        }
        ui.end_row();
        ui.label("Kind").help("show.sources_kind");
        egui::ComboBox::from_id_salt(("user-source-kind", i)).selected_text(kind_label(s.kind)).show_ui(ui, |ui| {
            for k in UserKind::ALL {
                changed |= ui.selectable_value(&mut s.kind, k, kind_label(k)).changed();
            }
        });
        ui.end_row();
        changed |= line(ui, "Site", "show.sources_site", &mut s.site, "https://www.everydaycompanion.com");
        changed |= line(
            ui,
            "Show page",
            "show.sources_show_page",
            &mut s.show_page,
            "https://www.everydaycompanion.com/setlists/{yyyy}{mm}{dd}a.asp",
        );
        changed |= line(
            ui,
            "Search page",
            "show.sources_search_page",
            &mut s.search_page,
            "https://site/search?q={artist}+{date}",
        );
        ui.label("");
        changed |= ui.checkbox(&mut s.enabled, "Use this source").changed();
        ui.end_row();
        ui.label("");
        changed |=
            ui.checkbox(&mut s.respect_robots, "Respect the site's robots.txt").help("show.sources_robots").changed();
        ui.end_row();
        ui.label("Notes").help("show.sources_add");
        changed |= ui.add(egui::TextEdit::multiline(&mut s.notes).desired_rows(2).desired_width(420.0)).changed();
        ui.end_row();
    });
    if !s.respect_robots {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "This site's robots.txt won't be checked when a pasted link is read. Following the site's terms of use is up to you.",
        );
    }
    if let Some(p) = s.check() {
        ui.colored_label(ui.visuals().warn_fg_color, format!("Check: {p}"));
    }
    changed
}

fn kind_label(k: UserKind) -> &'static str {
    match k {
        UserKind::Link => "Link: open the show's page, copy the setlist in",
        UserKind::Songfish => "Songfish site: looked up for you",
    }
}

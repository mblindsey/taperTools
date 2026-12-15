//! Tools › Download from archive.org: bring a show down from archive.org
//! as a show folder, every file checked against archive.org's MD5. The
//! work is in [`taper_core::iadownload`].

use eframe::egui;
use taper_core::iadownload::{self, Outcome};

use crate::help::HelpExt;
use crate::App;

/// The section's state.
#[derive(Default)]
pub struct DownloadState {
    /// The identifier or link, as typed.
    pub item: String,
    /// Also the MP3s and other copies archive.org made.
    pub all: bool,
}

impl App {
    pub(crate) fn ia_download_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Downloads a show from archive.org (the Live Music Archive, the Taper's Section or any item) into a \
             folder named after it, and checks every file against the MD5 archive.org keeps for it. Files already \
             there with the right MD5 are kept, so a download that stopped can be run again.",
        );
        ui.horizontal(|ui| {
            let l = ui.label("Identifier or link").help("tools.iadownload");
            ui.add(
                egui::TextEdit::singleline(&mut self.iadl.item)
                    .hint_text("gd1977-05-08.sbd.miller.flac16 or https://archive.org/details/…")
                    .desired_width(420.0),
            )
            .labelled_by(l.id)
            .help("tools.iadownload");
        });
        let id = iadownload::identifier_of(&self.iadl.item);
        if !self.iadl.item.trim().is_empty() && id.is_none() {
            ui.colored_label(crate::theme::error(ui), "That isn't an archive.org identifier or item link.");
        }
        let before = self.store.import_dest.clone();
        let music = taper_core::util::music_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "your Music folder".into());
        crate::pick_dir_button_or(ui, "Into folder:", "tools.iadownload_dest", &mut self.store.import_dest, &music);
        if self.store.import_dest != before {
            let _ = self.store.save();
        }
        ui.checkbox(&mut self.iadl.all, "Also the MP3s and other copies archive.org made").help("tools.iadownload_all");
        let busy = self.busy();
        if ui.add_enabled(!busy && id.is_some(), egui::Button::new("Download")).help("tools.iadownload").clicked() {
            let Some(id) = id else { return };
            let dest =
                self.store.import_dest.clone().or_else(taper_core::util::music_dir).unwrap_or_else(|| ".".into());
            let all = self.iadl.all;
            self.start(ctx, "Download from archive.org", move |r| {
                r.line(format!("Reading {id}'s file list on archive.org…"));
                let files = match iadownload::item_contents(&id) {
                    Ok(Some(f)) => iadownload::wanted(&f, all),
                    Ok(None) => {
                        r.line(format!("FAILED  archive.org has no item {id}"));
                        return false;
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        return false;
                    }
                };
                if files.is_empty() {
                    r.line(format!("FAILED  {id} has no files to download"));
                    return false;
                }
                let total: u64 = files.iter().map(|f| f.size).sum();
                r.line(format!("        {} files, {:.1} MB", files.len(), total as f64 / 1e6));
                let res = iadownload::download(
                    &id,
                    &files,
                    &dest,
                    |f, o| match o {
                        Outcome::Downloaded => r.line(format!("OK      {}", f.name)),
                        Outcome::AlreadyHere => {
                            r.line(format!("        {} (already here, {})", f.name, iadownload::kept_by(f)))
                        }
                        Outcome::Failed(why) => r.line(format!("FAILED  {}: {why}", f.name)),
                    },
                    |d, t| r.bytes(d, t),
                    || r.cancelled(),
                );
                match res {
                    Ok((folder, outcomes)) => {
                        let failed = outcomes.iter().filter(|(_, o)| matches!(o, Outcome::Failed(_))).count();
                        if failed == 0 {
                            r.line(format!(
                                "OK      {} files in {}, every one matching archive.org's MD5",
                                outcomes.len(),
                                folder.display()
                            ));
                            true
                        } else {
                            r.line(format!(
                                "FAILED  {failed} of {} files didn't download: run it again to fetch only those",
                                outcomes.len()
                            ));
                            false
                        }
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

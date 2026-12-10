//! Checking files against the checksum files that came with them (.ffp,
//! .md5, .st5, .sfv): Tools › Checksums and checks › Check files against
//! checksum files, a checksum file dropped on the window, and the right-click
//! menus' Verify checksums.
//!
//! Each checksum file's results go to the log as they come, and also to a
//! list in the section itself, with a mark for each file and a summary line,
//! so the answer doesn't depend on the log pane being open.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use eframe::egui;
use taper_core::checksum::{self, ChecksumKind, Status, VerifyLine};
use taper_core::integrate::CHECKSUM_EXTENSIONS;
use taper_core::util::expand_inputs;

use crate::help::HelpExt;
use crate::pick::FilterExt;
use crate::{App, Msg, Reporter};

/// One checksum file's results.
#[derive(Clone, Debug)]
pub(crate) struct ChecksumCheck {
    /// The checksum file.
    pub file: PathBuf,
    /// Each listed file's result, or why the checksum file couldn't be read.
    pub result: Result<Vec<VerifyLine>, String>,
}

impl ChecksumCheck {
    /// Files that match, and files listed.
    fn counts(&self) -> (usize, usize) {
        match &self.result {
            Ok(lines) => (lines.iter().filter(|l| l.status == Status::Ok).count(), lines.len()),
            Err(_) => (0, 0),
        }
    }

    fn passed(&self) -> bool {
        matches!(&self.result, Ok(lines) if lines.iter().all(|l| l.status == Status::Ok))
    }
}

/// What a result means, in a few words: the mark's tooltip, the list's
/// last column and the log's line.
fn detail(status: &Status) -> String {
    match status {
        Status::Ok => "matches".into(),
        Status::Mismatch { .. } => "doesn't match: damaged, or changed since the checksum file was made".into(),
        Status::Missing => "missing: not in the folder".into(),
        Status::Error(e) => format!("couldn't be checked: {e}"),
    }
}

/// "1 file", "12 files".
fn n_files(n: usize) -> String {
    if n == 1 {
        "1 file".into()
    } else {
        format!("{n} files")
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// The summary line for a set of results: files that match, files listed,
/// and checksum files that couldn't be read.
pub(crate) fn summary(checks: &[ChecksumCheck]) -> (usize, usize, usize) {
    checks.iter().fold((0, 0, 0), |(ok, n, bad), c| {
        let (o, t) = c.counts();
        (ok + o, n + t, bad + usize::from(c.result.is_err()))
    })
}

/// Checks every file listed in each checksum file, logging each result and
/// sending each checksum file's results to the section's list.
pub(crate) fn verify_checksum_files(r: &Reporter, list: &[PathBuf]) -> bool {
    let mut checks = Vec::new();
    for (i, c) in list.iter().enumerate() {
        if r.cancelled() {
            r.line("Stopped.");
            return false;
        }
        let name = file_name(c);
        let check = match checksum::verify(c, |_| {}) {
            Ok(lines) => {
                r.line(format!("Checking {} listed in {}", n_files(lines.len()), c.display()));
                for l in &lines {
                    match l.status {
                        Status::Ok => r.line(format!("OK      {}", l.name)),
                        _ => r.line(format!("FAILED  {}: {}", l.name, detail(&l.status))),
                    }
                }
                ChecksumCheck { file: c.clone(), result: Ok(lines) }
            }
            Err(e) => ChecksumCheck { file: c.clone(), result: Err(e.to_string()) },
        };
        match &check.result {
            Ok(_) => {
                let (ok, n) = check.counts();
                if ok == n {
                    r.line(format!("{} listed in {name}: all match.", n_files(n)));
                } else {
                    r.line(format!("FAILED  {} listed in {name}: {} failed.", n_files(n), n - ok));
                }
            }
            Err(e) => r.line(format!("FAILED  {}: {e}", c.display())),
        }
        r.send(Msg::Checked(check.clone()));
        checks.push(check);
        r.files(i + 1, list.len());
    }
    if checks.len() > 1 {
        let (ok, n, unread) = summary(&checks);
        if ok == n && unread == 0 {
            r.line(format!("{} in {} checksum files: all match.", n_files(n), checks.len()));
        } else {
            r.line(format!(
                "FAILED  {} in {} checksum files: {} failed; {unread} checksum files couldn't be read.",
                n_files(n),
                checks.len(),
                n - ok
            ));
        }
    }
    checks.iter().all(ChecksumCheck::passed)
}

/// The checksum files in these folders (and their subfolders, for a show
/// split into disc folders), in name order.
pub(crate) fn checksum_files_in(folders: &[PathBuf], recursive: bool) -> Vec<PathBuf> {
    let mut list = expand_inputs(folders, CHECKSUM_EXTENSIONS, recursive).unwrap_or_default();
    list.retain(|p| ChecksumKind::from_extension(p).is_some());
    list
}

/// The state of the section's Check part: the last check's results.
#[derive(Default)]
pub(crate) struct VerifyState {
    pub results: Vec<ChecksumCheck>,
    /// Why nothing was checked (no checksum files found), shown in place
    /// of the results.
    pub note: Option<String>,
}

impl App {
    /// Starts checking these checksum files, replacing the last results.
    pub(crate) fn start_verify(&mut self, ctx: &egui::Context, name: &str, list: Vec<PathBuf>) {
        if self.busy() {
            self.status = "Wait for the job that's running to finish, then check again".into();
            return;
        }
        self.verify.results.clear();
        self.verify.note = None;
        if list.is_empty() {
            let why = "No .ffp, .md5, .st5 or .sfv files there".to_string();
            self.status = why.clone();
            self.verify.note = Some(why);
            return;
        }
        self.start(ctx, name, move |r| verify_checksum_files(&r, &list));
    }

    /// Tools › Checksums and checks: the Check row and the last results.
    pub(crate) fn verify_files_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, files: &[PathBuf]) {
        ui.label(egui::RichText::new("Check files against their checksum files").strong()).help("verify.verify_files");
        ui.horizontal_wrapped(|ui| {
            let busy = self.busy();
            if ui.add_enabled(!busy, egui::Button::new("Choose checksum files…")).help("verify.verify_files").clicked()
            {
                if let Some(list) = rfd::FileDialog::new().filter("Checksum files", CHECKSUM_EXTENSIONS).pick_files() {
                    self.start_verify(ctx, "Verify checksums", list);
                }
            }
            if ui.add_enabled(!busy, egui::Button::new("Choose a show folder…")).help("verify.verify_folder").clicked()
            {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.start_verify(ctx, "Verify checksums", checksum_files_in(&[dir], true));
                }
            }
            if ui
                .add_enabled(!busy && !files.is_empty(), egui::Button::new("These files' folders"))
                .help("verify.verify_here")
                .clicked()
            {
                let folders: BTreeSet<PathBuf> =
                    files.iter().filter_map(|f| f.parent().map(Path::to_path_buf)).collect();
                let folders: Vec<PathBuf> = folders.into_iter().collect();
                self.start_verify(ctx, "Verify checksums", checksum_files_in(&folders, false));
            }
        });
        if let Some(note) = &self.verify.note {
            ui.colored_label(crate::theme::warn(ui), note);
        }
        if self.verify.results.is_empty() {
            return;
        }
        let (ok, n, unread) = summary(&self.verify.results);
        let all_good = ok == n && unread == 0;
        let mut text = if all_good {
            format!("{} checked: all match their checksums", n_files(n))
        } else {
            let mut t = format!("{} checked: {} failed", n_files(n), n - ok);
            if unread > 0 {
                t.push_str(&format!("; {unread} checksum files couldn't be read"));
            }
            t
        };
        if self.busy() {
            text.push_str(" so far (still checking)");
        }
        let color = if all_good { crate::theme::ok(ui) } else { crate::theme::error(ui) };
        ui.label(egui::RichText::new(text).strong().color(color)).help("verify.results");
        let single = self.verify.results.len() == 1;
        for c in &self.verify.results {
            let (o, t) = c.counts();
            let head = match &c.result {
                Ok(_) => format!("{}: {o} of {t} OK", file_name(&c.file)),
                Err(_) => format!("{}: couldn't be read", file_name(&c.file)),
            };
            let color = if c.passed() { crate::theme::ok(ui) } else { crate::theme::error(ui) };
            egui::CollapsingHeader::new(egui::RichText::new(head).color(color))
                .id_salt(("verify-result", &c.file))
                .default_open(single || !c.passed())
                .show(ui, |ui| match &c.result {
                    Err(e) => {
                        ui.colored_label(crate::theme::error(ui), e);
                    }
                    Ok(lines) => {
                        egui::Grid::new(("verify-grid", &c.file)).striped(true).num_columns(3).show(ui, |ui| {
                            for l in lines {
                                let good = l.status == Status::Ok;
                                let (mark, color) = if good {
                                    ("OK", crate::theme::ok(ui))
                                } else {
                                    ("FAILED", crate::theme::error(ui))
                                };
                                ui.label(egui::RichText::new(mark).monospace().color(color));
                                ui.label(&l.name).on_hover_text(l.path.display().to_string());
                                if good {
                                    ui.weak(detail(&l.status));
                                } else {
                                    ui.colored_label(color, detail(&l.status));
                                }
                                ui.end_row();
                            }
                        });
                    }
                })
                .header_response
                .on_hover_text(c.file.display().to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(status: Status) -> VerifyLine {
        VerifyLine { name: "a.flac".into(), path: "a.flac".into(), status }
    }

    #[test]
    fn summary_counts_files_and_unreadable_lists() {
        let checks = vec![
            ChecksumCheck { file: "a.ffp".into(), result: Ok(vec![line(Status::Ok), line(Status::Missing)]) },
            ChecksumCheck { file: "b.md5".into(), result: Ok(vec![line(Status::Ok)]) },
            ChecksumCheck { file: "c.sfv".into(), result: Err("no checksum lines found".into()) },
        ];
        assert_eq!(summary(&checks), (2, 3, 1));
        assert!(!checks[0].passed());
        assert!(checks[1].passed());
        assert!(!checks[2].passed());
    }
}

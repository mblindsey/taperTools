//! Split into shows: one recording holding more than one band's set (the
//! opener and the headliner, the recorder left running between them)
//! becomes a show for each band, each a project in a folder of its own
//! with its part of the audio copied there sample for sample (see
//! `taper_core::divide`). Each band's show then goes through the usual
//! steps; Render makes its show folder inside the part's folder.

use super::*;
use taper_core::divide::{self, Part};
use taper_core::project::Show;
use taper_core::render::Phase;

/// One show in the Split into shows window.
#[derive(Clone, Debug, Default)]
pub(crate) struct PartForm {
    pub(crate) band: String,
    pub(crate) date: String,
    /// The folder's name. Filled in from the band and date, by the folder
    /// naming on Render, until it is typed over.
    pub(crate) folder: String,
    folder_typed: bool,
}

/// The Split into shows window.
#[derive(Clone, Debug, Default)]
pub(crate) struct DivideForm {
    /// For each split (by index), whether the recording is divided there.
    pub(crate) at: Vec<bool>,
    /// One show per part, in order.
    pub(crate) parts: Vec<PartForm>,
    /// Where the folders are made.
    pub(crate) parent: PathBuf,
}

impl DivideForm {
    /// The splits picked to divide at.
    pub(crate) fn picked(&self) -> Vec<usize> {
        self.at.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| i).collect()
    }
}

/// After splitting: the projects saved, to open one now or later.
#[derive(Clone, Debug, Default)]
pub(crate) struct Divided {
    pub(crate) projects: Vec<PathBuf>,
}

impl App {
    /// The project the split would divide, as it is set up now.
    fn divide_project(&self) -> taper_core::project::Project {
        self.project(None)
    }

    /// The suggested folder name for a part: what the folder naming on
    /// Render (and its preset) gives this band's show on this date, without
    /// the format (`goose2026-11-04`). Empty until both are given.
    pub(crate) fn suggest_folder(&self, band: &str, date: &str) -> String {
        if band.trim().is_empty() || date.trim().is_empty() {
            return String::new();
        }
        let p = self.divide_project();
        let abbr = taper_core::bands::resolve_offline(&self.store, band).map(|(a, _)| a).unwrap_or_default();
        let part = Part { artist: band.into(), date: date.into(), abbr, ..Default::default() };
        let show: Show = part.show(&p.show);
        let name = p.render.naming.side_files(&show.name_parts(String::new()));
        if name.is_empty() {
            // A folder pattern that leaves nothing: the date and band.
            taper_core::ops::sanitize_file_name(&format!("{} {}", date.trim(), band.trim()))
        } else {
            name
        }
    }

    /// Open the Split into shows window: divided at the only split, or the
    /// selected one, or the one nearest the playhead.
    pub(crate) fn open_divide(&mut self) {
        let ed = &self.editor;
        let n = ed.marks.len();
        if n < 2 {
            return;
        }
        let mut at = vec![false; n];
        let pick = if n == 2 {
            1
        } else if let Some(i) = ed.selected.filter(|&i| i > 0) {
            i
        } else {
            let pos = ed.position() as i64;
            (1..n).min_by_key(|&i| (ed.marks[i].frame as i64 - pos).abs()).unwrap_or(1)
        };
        at[pick] = true;
        let parent = self
            .render
            .save_in
            .clone()
            .or_else(|| ed.recording().first().and_then(|p| p.parent().map(Path::to_path_buf)))
            .unwrap_or_default();
        let date = self.show.date.trim().to_string();
        let mut form = DivideForm { at, parts: Vec::new(), parent };
        sync_parts(&mut form, &date);
        self.divide = Some(form);
        self.refresh_folder_names();
    }

    /// Fill in each part's folder name that hasn't been typed over.
    pub(crate) fn refresh_folder_names(&mut self) {
        let Some(form) = &self.divide else { return };
        let names: Vec<Option<String>> =
            form.parts.iter().map(|p| (!p.folder_typed).then(|| self.suggest_folder(&p.band, &p.date))).collect();
        if let Some(form) = &mut self.divide {
            for (p, n) in form.parts.iter_mut().zip(names) {
                if let Some(n) = n {
                    p.folder = n;
                }
            }
        }
    }

    /// The parts as `taper_core::divide` takes them.
    fn divide_parts(&self, form: &DivideForm) -> Vec<Part> {
        form.parts
            .iter()
            .map(|p| Part {
                folder: form.parent.join(taper_core::ops::sanitize_file_name(p.folder.trim())),
                artist: p.band.trim().to_string(),
                date: p.date.trim().to_string(),
                abbr: taper_core::bands::resolve_offline(&self.store, &p.band).map(|(a, _)| a).unwrap_or_default(),
            })
            .collect()
    }

    /// Start copying the parts and saving their projects, in the background.
    fn start_divide(&mut self, ctx: &egui::Context) {
        let Some(form) = self.divide.clone() else { return };
        if self.job.is_some() {
            self.status = "Wait for the job that's running to finish first.".into();
            return;
        }
        self.capture_plugin_states();
        let project = self.divide_project();
        let at = form.picked();
        let parts = self.divide_parts(&form);
        let shows = parts.len();
        self.divide = None;
        self.start(ctx, "Split into shows", move |r| {
            let mut last = None;
            let res = divide::divide(
                &project,
                &at,
                &parts,
                |m| r.line(format!("OK      {m}")),
                |phase, done, total| {
                    if r.cancelled() {
                        return Err(taper_core::Error::msg("stopped"));
                    }
                    if last != Some(phase) {
                        last = Some(phase);
                        r.stage(match phase {
                            Phase::Writing(k) => format!("Copying show {} of {shows}", k + 1),
                            _ => "Passing the part left out".to_string(),
                        });
                    }
                    r.progress(done as usize, total as usize);
                    Ok(())
                },
            );
            match res {
                Ok(projects) => {
                    r.line(format!("{} shows saved, each with its project", projects.len()));
                    r.send(Msg::Divided(projects));
                    true
                }
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    false
                }
            }
        });
    }

    /// The Split into shows window, and after it, the one that offers to
    /// open a show.
    pub(crate) fn divide_window(&mut self, ctx: &egui::Context) {
        self.divided_window(ctx);
        let Some(mut form) = self.divide.take() else { return };
        let (rate, total) = self.editor.file.as_ref().map_or((44100, 0), |f| (f.format.sample_rate, f.frames));
        let project = self.divide_project();
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        let mut changed = false;
        egui::Window::new("Split into shows")
            .id(egui::Id::unique("divide-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(
                    "Each part of the recording becomes a show of its own: its audio is copied, sample for \
                     sample, into a new WAV in a folder of its own, with a project beside it. The recording \
                     itself isn't changed.",
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.strong("Split the recording at").help("editor.split_into_shows");
                    // A festival recording with a split only where each
                    // act changes over: every split at once.
                    if ui.small_button("Every split").help("editor.split_into_shows").clicked() {
                        form.at.iter_mut().skip(1).for_each(|a| *a = true);
                        changed = true;
                    }
                    if ui.small_button("None").help("editor.split_into_shows").clicked() {
                        form.at.iter_mut().for_each(|a| *a = false);
                        changed = true;
                    }
                });
                let marks = &self.editor.marks;
                egui::ScrollArea::vertical().id_salt("divide-at").max_height(120.0).show(ui, |ui| {
                    for (i, m) in marks.iter().enumerate().skip(1) {
                        let mut text = format!("split {:02} at {}", i + 1, clock(m.frame, rate));
                        if !m.title.trim().is_empty() {
                            text += &format!(" ({})", m.title.trim());
                        }
                        if m.cut_from.is_some() {
                            text += ", after a set break cut out (left out of both shows)";
                        }
                        if ui.checkbox(&mut form.at[i], text).changed() {
                            changed = true;
                        }
                    }
                });
                let picked = form.picked();
                let spans = divide::spans(&project, &picked);
                ui.add_space(6.0);
                ui.strong("The shows");
                ui.weak("Give each the band and the date it was played: the folder is named from them, as Render names show folders.");
                if let Ok(spans) = &spans {
                    // A festival stage recorded all day: eight acts or more scroll.
                    egui::ScrollArea::vertical().id_salt("divide-parts-scroll").max_height(330.0).show(ui, |ui| {
                    egui::Grid::new("divide-parts").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                        for (k, (part, &(a, b))) in form.parts.iter_mut().zip(spans).enumerate() {
                            let b = b.unwrap_or(total);
                            ui.strong(format!("Show {}", k + 1));
                            ui.weak(format!(
                                "{} to {} ({})",
                                clock(a, rate),
                                clock(b, rate),
                                clock(b.saturating_sub(a), rate)
                            ));
                            ui.end_row();
                            ui.label("Band");
                            let r = ui
                                .add(egui::TextEdit::singleline(&mut part.band).hint_text("the band's name").desired_width(260.0))
                                .help("editor.split_into_shows");
                            changed |= r.changed();
                            ui.end_row();
                            ui.label("Date");
                            let r = ui
                                .add(egui::TextEdit::singleline(&mut part.date).hint_text("YYYY-MM-DD").desired_width(120.0))
                                .help("editor.split_into_shows");
                            changed |= r.changed();
                            ui.end_row();
                            ui.label("Folder");
                            let r = ui
                                .add(
                                    egui::TextEdit::singleline(&mut part.folder)
                                        .hint_text("band and date, e.g. goose2026-11-04")
                                        .desired_width(260.0),
                                )
                                .help("editor.split_into_shows");
                            if r.changed() {
                                part.folder_typed = !part.folder.trim().is_empty();
                                changed = true;
                            }
                            ui.end_row();
                        }
                    });
                    });
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Make the folders in");
                    ui.monospace(form.parent.display().to_string());
                    if ui.button("Choose…").help("editor.split_into_shows").clicked() {
                        if let Some(d) = rfd::FileDialog::new().set_directory(&form.parent).pick_folder() {
                            form.parent = d;
                        }
                    }
                });
                let parts = self.divide_parts(&form);
                let mut problems: Vec<String> = match &spans {
                    Err(e) => vec![e.to_string()],
                    Ok(_) => divide::problems(&parts),
                };
                if form.parent.as_os_str().is_empty() {
                    problems.push("choose where to make the folders".into());
                }
                for p in problems.iter().take(4) {
                    ui.colored_label(crate::theme::error(ui), p);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let n = form.parts.len();
                    if ui
                        .add_enabled(problems.is_empty(), egui::Button::new(format!("Split into {n} shows")))
                        .help("editor.split_into_shows")
                        .clicked()
                    {
                        go = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if !open || cancel {
            return;
        }
        if changed {
            let date = self.show.date.trim().to_string();
            sync_parts(&mut form, &date);
        }
        self.divide = Some(form);
        if changed {
            self.refresh_folder_names();
        }
        if go {
            self.start_divide(ctx);
        }
    }

    /// The shows were saved: open one now, or come back to them later.
    fn divided_window(&mut self, ctx: &egui::Context) {
        let Some(done) = self.divided.clone() else { return };
        let mut open_one: Option<PathBuf> = None;
        let mut close = false;
        let mut open = true;
        egui::Window::new("Shows saved")
            .id(egui::Id::unique("divided-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} shows were saved, each in its own folder with its project. Open one to work on it now, \
                     or open them later with File › Open project.",
                    done.projects.len()
                ));
                ui.add_space(4.0);
                for p in &done.projects {
                    ui.horizontal(|ui| {
                        if ui.button("Open").help("editor.split_into_shows").clicked() {
                            open_one = Some(p.clone());
                        }
                        ui.monospace(p.display().to_string());
                    });
                }
                ui.add_space(4.0);
                ui.weak("Opening one puts away what's open now; save it first to keep the whole recording's splits.");
                if ui.button("Later").help("editor.split_into_shows").clicked() {
                    close = true;
                }
            });
        if let Some(p) = open_one {
            self.divided = None;
            self.open_project(&p, ctx);
        } else if close || !open {
            self.divided = None;
        }
    }
}

/// One show per part: as many as the splits picked make, keeping what was
/// typed for each. A new one starts with the show's date (the bands
/// usually played the same night).
fn sync_parts(form: &mut DivideForm, date: &str) {
    let want = form.picked().len() + 1;
    form.parts.truncate(want);
    while form.parts.len() < want {
        form.parts.push(PartForm { date: date.to_string(), ..Default::default() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_show_per_part_keeping_what_was_typed() {
        let mut f = DivideForm { at: vec![false, true, false, false], ..Default::default() };
        sync_parts(&mut f, "2026-11-04");
        assert_eq!(f.parts.len(), 2);
        assert_eq!(f.parts[1].date, "2026-11-04");
        f.parts[0].band = "The Openers".into();
        f.at[3] = true;
        sync_parts(&mut f, "2026-11-04");
        assert_eq!(f.parts.len(), 3);
        assert_eq!(f.parts[0].band, "The Openers");
        f.at[1] = false;
        f.at[3] = false;
        f.at[2] = true;
        sync_parts(&mut f, "");
        assert_eq!(f.parts.len(), 2);
    }
}

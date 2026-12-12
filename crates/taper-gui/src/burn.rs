//! Tools › Burn a CD: a show to an audio CD, disc-at-once, exactly as its
//! cue sheet (or its files) lays it out, then read back and checked
//! ([`taper_core::burn`]). Like the Rip a CD section next to it, but the
//! other way.

use std::path::PathBuf;

use eframe::egui;
use taper_core::burn::{self, BurnOptions, BurnerInfo, Plan, WriteOptions};
use taper_core::rip::{Progress, MAX_OFFSET};

use crate::help::HelpExt;
use crate::pick::FilterExt;
use crate::{App, Msg, Reporter};

/// The Burn a CD section's state.
pub struct BurnState {
    /// The burners found (None until looked for), and the chosen one.
    pub burners: Option<Vec<BurnerInfo>>,
    pub burner: usize,
    /// What to burn: a cue sheet, or audio files in track order.
    pub inputs: Vec<PathBuf>,
    /// The disc planned from them, or why it can't be.
    pub plan: Option<Result<Plan, String>>,
    /// The chosen burner's write offset, and the burner it is for.
    pub write_offset: i32,
    pub offset_for: String,
    /// Write speed as a multiple of 1x; 0 lets the drive choose.
    pub speed: u16,
    pub simulate: bool,
    pub verify: bool,
    pub cd_text: bool,
    /// Blank a used CD-RW first: None no, Some(true) quickly, Some(false) all of it.
    pub blank: Option<bool>,
    /// The write offset a verify found for a burner: name and offset.
    pub suggested: Option<(String, i32)>,
}

impl Default for BurnState {
    fn default() -> Self {
        let d = BurnOptions::default();
        BurnState {
            burners: None,
            burner: 0,
            inputs: Vec::new(),
            plan: None,
            write_offset: 0,
            offset_for: String::new(),
            speed: 0,
            simulate: false,
            verify: d.verify,
            cd_text: d.write.cd_text,
            blank: None,
            suggested: None,
        }
    }
}

/// What Stop costs while a disc is being written or blanked.
const STOP_WARNING: &str = "Stopping now leaves the disc unusable: a CD-R can't be written again, and a CD-RW must \
                            be blanked first.";

/// A burn's progress, for the log and the progress window. While the
/// laser is on (writing for real, or blanking), Stop asks first.
fn report(r: &Reporter, p: Progress) {
    match p {
        Progress::Stage(s) => {
            r.line(format!("{s}..."));
            let harmful = s == "Writing" || s.starts_with("Blanking");
            r.stop_warning(harmful.then_some(STOP_WARNING));
            r.stage(s);
        }
        Progress::Sectors(d, t) => r.sectors(d, t),
        Progress::Note(n) => r.line(format!("  {n}")),
    }
}

impl App {
    /// Plans the disc for `inputs`.
    pub(crate) fn burn_inputs(&mut self, inputs: Vec<PathBuf>) {
        self.burn.plan = (!inputs.is_empty()).then(|| burn::plan(&inputs).map_err(|e| e.to_string()));
        self.burn.inputs = inputs;
    }

    pub(crate) fn burn_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Burns a show to an audio CD in one pass (disc-at-once), exactly as its cue sheet lays it out: gaps, \
             hidden audio before track 1, pre-emphasis flags and CD-Text included, with no gaps added between \
             tracks. The disc is then read back and every track checked against the show.",
        );
        if self.burn.burners.is_none() {
            self.burn.burners = Some(burn::burners());
        }
        let burners = self.burn.burners.clone().unwrap_or_default();
        let busy = self.busy();
        ui.horizontal(|ui| {
            let l = ui.label("Burner").help("burn.burner");
            if burners.is_empty() {
                ui.weak("No CD writer found.");
            } else {
                self.burn.burner = self.burn.burner.min(burners.len() - 1);
                let b = &burners[self.burn.burner];
                egui::ComboBox::from_id_salt("burn_drive")
                    .selected_text(format!("{}  ({})", b.name, b.path))
                    .show_ui(ui, |ui| {
                        for (i, d) in burners.iter().enumerate() {
                            ui.selectable_value(&mut self.burn.burner, i, format!("{}  ({})", d.name, d.path));
                        }
                    })
                    .response
                    .labelled_by(l.id)
                    .help("burn.burner");
            }
            // Not while burning: libburn can't scan a busy drive, and the
            // list would come back empty.
            if ui.add_enabled(!busy, egui::Button::new("Look again")).help("burn.burner").clicked() {
                self.burn.burners = Some(burn::burners());
            }
        });

        ui.horizontal(|ui| {
            ui.label("Show").help("burn.source");
            if ui.add_enabled(!busy, egui::Button::new("Cue sheet or files…")).help("burn.source").clicked() {
                let mut exts = vec!["cue"];
                exts.extend(taper_core::audio::AUDIO_EXTENSIONS);
                if let Some(files) = rfd::FileDialog::new().filter("Cue sheet or audio", &exts).pick_files() {
                    self.burn_inputs(files);
                }
            }
            let files = self.lossless_targets();
            if ui
                .add_enabled(!busy && !files.is_empty(), egui::Button::new("The Files tab's files"))
                .help("burn.files_tab")
                .clicked()
            {
                self.burn_inputs(files);
            }
        });
        match &self.burn.plan {
            None => {
                ui.weak("Choose a cue sheet, or audio files in track order (16-bit, 44.1 kHz stereo).");
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            Some(Ok(plan)) => {
                let what = match self.burn.inputs.as_slice() {
                    [one] => one.display().to_string(),
                    many => format!("{} files", many.len()),
                };
                ui.label(what);
                egui::ScrollArea::vertical().id_salt("burn_plan").max_height(160.0).show(ui, |ui| {
                    ui.monospace(plan.describe().trim_end());
                });
                for p in plan.problems() {
                    ui.colored_label(ui.visuals().error_fg_color, p);
                }
            }
        }

        let Some(b) = burners.get(self.burn.burner).cloned() else { return };
        // The write offset remembered for this burner.
        if self.burn.offset_for != b.name {
            self.burn.write_offset = self.store.write_offsets.get(&b.name).copied().unwrap_or(0);
            self.burn.offset_for = b.name.clone();
        }
        let read_offset = self.store.drive_offsets.get(&b.name).copied();
        ui.horizontal(|ui| {
            let l = ui.label("Write offset (samples)").help("burn.write_offset");
            if ui
                .add(egui::DragValue::new(&mut self.burn.write_offset).range(-MAX_OFFSET..=MAX_OFFSET))
                .labelled_by(l.id)
                .help("burn.write_offset")
                .changed()
            {
                self.store.write_offsets.insert(b.name.clone(), self.burn.write_offset);
                let _ = self.store.save();
            }
            match read_offset {
                Some(o) => ui.weak(format!("read offset {o:+} (for checking)")),
                None => ui.weak("read offset not set: set it in Rip a CD, for checking"),
            }
            .help("burn.read_offset");
        });
        if let Some((name, w)) =
            self.burn.suggested.clone().filter(|(n, w)| *n == b.name && *w != self.burn.write_offset)
        {
            ui.horizontal(|ui| {
                ui.label(format!("Checking found this burner's write offset is {w:+}."));
                if ui.button("Use it").help("burn.write_offset").clicked() {
                    self.burn.write_offset = w;
                    self.store.write_offsets.insert(name, w);
                    let _ = self.store.save();
                    self.burn.suggested = None;
                }
            });
        }
        ui.horizontal(|ui| {
            let l = ui.label("Speed").help("burn.speed");
            let text = |s: u16| if s == 0 { "Auto".to_string() } else { format!("{s}x") };
            egui::ComboBox::from_id_salt("burn_speed")
                .selected_text(text(self.burn.speed))
                .show_ui(ui, |ui| {
                    for s in [0u16, 1, 2, 4, 8, 16, 24] {
                        ui.selectable_value(&mut self.burn.speed, s, text(s));
                    }
                })
                .response
                .labelled_by(l.id);
            let l = ui.label("Used CD-RW").help("burn.blank");
            let text = |b: Option<bool>| match b {
                None => "Don't blank",
                Some(true) => "Blank quickly first",
                Some(false) => "Blank fully first",
            };
            egui::ComboBox::from_id_salt("burn_blank")
                .selected_text(text(self.burn.blank))
                .show_ui(ui, |ui| {
                    for v in [None, Some(true), Some(false)] {
                        ui.selectable_value(&mut self.burn.blank, v, text(v));
                    }
                })
                .response
                .labelled_by(l.id);
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.burn.verify, "Check the disc after burning").help("burn.verify");
            ui.checkbox(&mut self.burn.cd_text, "Write CD-Text").help("burn.cd_text");
            ui.add_enabled(!cfg!(windows), egui::Checkbox::new(&mut self.burn.simulate, "Test write (laser off)"))
                .help("burn.simulate");
        });
        let ready = matches!(&self.burn.plan, Some(Ok(p)) if p.problems().is_empty());
        let label = if self.burn.simulate { "Test write" } else { "Burn" };
        if ui.add_enabled(!busy && ready, egui::Button::new(label)).help("burn.burn").clicked() {
            let Some(Ok(plan)) = self.burn.plan.clone() else { return };
            let opts = BurnOptions {
                write: WriteOptions {
                    speed: (self.burn.speed > 0).then_some(self.burn.speed),
                    simulate: self.burn.simulate && !cfg!(windows),
                    cd_text: self.burn.cd_text,
                },
                write_offset: self.burn.write_offset,
                blank: self.burn.blank,
                verify: self.burn.verify,
                read_offset,
            };
            let (path, name) = (b.path.clone(), b.name.clone());
            self.burn.suggested = None;
            self.start(ctx, label, move |r| {
                let cancel = || r.cancelled();
                let result = burn::open(&path)
                    .and_then(|mut bu| burn::burn(bu.as_mut(), &plan, &opts, &mut |p| report(&r, p), &cancel));
                match result {
                    Ok(rep) => {
                        for l in rep.log_text.lines() {
                            r.line(l);
                        }
                        if let Some(w) = rep.verify.as_ref().and_then(|v| v.suggested_write_offset) {
                            if w != opts.write_offset {
                                r.send(Msg::WriteOffset(name, w));
                            }
                        }
                        rep.ok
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

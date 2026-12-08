//! The Render tab: the last step. The recording as set up in the Editor
//! (its files joined, its processing, its splits) and the details from Show
//! info become new files: the tracks in the chosen format, their tags, and
//! when asked checksums, a cue sheet, the info file and the project.
//! The source files are only read.

use super::*;
use taper_core::dsp::Dither;
use taper_core::project::{self as shared, Note, RenderSettings as SavedRender, Show as SavedShow};
use taper_core::render::Phase;
use taper_core::PcmFormat;

pub(crate) struct RenderState {
    pub format: OutputFormat,
    pub flac_level: u32,
    pub mp3: String,
    pub vorbis_q: f32,
    pub opus_kbps: u32,
    /// "same", "16", "24", "32" or "32f".
    pub bits: String,
    /// Empty for the recording's own rate.
    pub rate: String,
    pub dither: Dither,
    /// Where the tracks go; `None` makes a folder next to the recording.
    pub out_dir: Option<PathBuf>,
    /// File names: %n track number, %t title, %p performer.
    pub pattern: String,
    pub ffp: bool,
    pub md5: bool,
    pub cue: bool,
    pub info: bool,
    pub tags: bool,
    pub save_project: bool,
    pub overwrite: bool,
    /// Keep recorder metadata in WAV output too (Broadcast WAV).
    pub bwf_wav: bool,
}

/// The bit depths offered, as kept in settings and projects ("32" is
/// integer, "32f" floating point).
pub(crate) const BIT_DEPTHS: [&str; 4] = ["16", "24", "32", "32f"];

/// How a bit depth setting reads in a list: "16-bit", "32-bit integer",
/// "32-bit float", or "as recorded" for "same". 32-bit is spelled out
/// because both kinds exist and plain "32" next to "32f" puzzled people.
pub(crate) fn bits_label(bits: &str) -> String {
    match bits {
        "same" => "as recorded".into(),
        "32" => "32-bit integer".into(),
        "32f" => "32-bit float".into(),
        b => format!("{b}-bit"),
    }
}

impl Default for RenderState {
    fn default() -> Self {
        // The starting values are the project file's, so the two agree.
        SavedRender::default().into()
    }
}

/// Output formats offered, lossless first.
pub(crate) use taper_core::project::FORMATS;

impl RenderState {
    pub fn sample(&self) -> Result<Option<ops::SampleFormat>, String> {
        SavedRender::from(self).sample()
    }

    pub fn rate(&self) -> Result<Option<u32>, String> {
        SavedRender::from(self).rate()
    }

    /// The info file's format line for audio written as `fmt`.
    pub fn format_line(&self, fmt: Option<PcmFormat>) -> Option<String> {
        SavedRender::from(self).format_line(fmt)
    }
}

impl App {
    /// The format the tracks will be written in, as far as it's known.
    pub(crate) fn planned_output_format(&self) -> Option<PcmFormat> {
        let src = self.editor.source_format()?;
        let channels = if self.process.mixer_on || self.process.mono {
            if self.process.mono {
                1
            } else {
                2
            }
        } else {
            src.channels
        };
        let sample = self.render.sample().ok().flatten();
        Some(PcmFormat {
            sample_rate: self.render.rate().ok().flatten().unwrap_or(src.sample_rate),
            channels,
            bits_per_sample: sample.map_or(src.bits_per_sample, |s| s.bits),
            float: sample.map_or(src.float, |s| s.float),
        })
    }

    /// The folder Render writes to: the one chosen, or a new folder next to
    /// the recording named after the show.
    pub(crate) fn render_folder(&self) -> Option<PathBuf> {
        if let Some(d) = &self.render.out_dir {
            return Some(d.clone());
        }
        let first = self.editor.recording().first()?;
        Some(shared::default_folder(first, &SavedShow::from(&self.show), self.render.format))
    }

    pub(crate) fn render_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        help::heading(ui, "Render", "tab.render");
        ui.label(
            "The last step: when the recording sounds right in the Editor and the details are filled in on Show info, \
             write the finished tracks. New files are made; the recording's own files are never changed.",
        );
        self.ensure_recording(ctx);
        let rec = self.editor.recording().clone();
        if rec.layout.is_empty() {
            ui.add_space(12.0);
            ui.label("Nothing to render yet: add the recording on the Files tab and open it in the Editor.");
            return;
        }
        // The button stays in view below the settings, however tall they get.
        egui::Panel::bottom("render-run").show(ui, |ui| {
            ui.add_space(4.0);
            let problem = self.render_problem();
            if let Some(p) = &problem {
                ui.colored_label(egui::Color32::LIGHT_RED, p);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.busy() && problem.is_none(), egui::Button::new("Render to output files"))
                    .help("render.run")
                    .clicked()
                {
                    self.start_render(ctx);
                }
                if let Some(f) = self.render_folder() {
                    ui.weak(format!("into {}", f.display()));
                }
            });
            ui.add_space(4.0);
        });
        egui::ScrollArea::vertical().id_salt("render").auto_shrink(false).show(ui, |ui| {
            help::section(ui, "What gets rendered", "render.summary");
            let tracks = self.editor.planned_tracks();
            for (i, t) in rec.layout.iter().enumerate() {
                ui.label(format!(
                    "Recording{}: {}",
                    if rec.layout.len() > 1 { format!(" track {}", i + 1) } else { String::new() },
                    taper_core::layout::describe_track(t)
                ));
            }
            ui.label(format!(
                "{} track{} from your splits; processing from the Editor ({}).",
                tracks.len(),
                if tracks.len() == 1 { "" } else { "s" },
                self.processing_summary()
            ));

            ui.separator();
            help::section(ui, "File format", "render.format");
            let r = &mut self.render;
            egui::Grid::new("render-format").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Format").help("render.format");
                egui::ComboBox::from_id_salt("render-fmt")
                    .selected_text(r.format.label())
                    .show_ui(ui, |ui| {
                        for f in FORMATS {
                            ui.selectable_value(&mut r.format, f, f.label());
                        }
                    })
                    .response
                    .help("render.format");
                ui.end_row();
                match r.format {
                    OutputFormat::Flac => {
                        ui.label("FLAC level").help("convert.flac_level");
                        ui.add(egui::Slider::new(&mut r.flac_level, 0..=8)).help("convert.flac_level");
                        ui.end_row();
                    }
                    OutputFormat::Mp3 => {
                        ui.label("MP3 mode").help("convert.mp3");
                        mp3_combo(ui, "render-mp3", &mut r.mp3);
                        ui.end_row();
                    }
                    OutputFormat::Ogg => {
                        ui.label("Vorbis quality").help("convert.vorbis");
                        ui.add(egui::Slider::new(&mut r.vorbis_q, -1.0..=10.0).step_by(0.5)).help("convert.vorbis");
                        ui.end_row();
                    }
                    OutputFormat::Opus => {
                        ui.label("Opus kbps").help("convert.opus");
                        ui.add(egui::Slider::new(&mut r.opus_kbps, 32..=510)).help("convert.opus");
                        ui.end_row();
                    }
                    _ => {}
                }
                ui.label("Bit depth").help("render.bits");
                egui::ComboBox::from_id_salt("render-bits")
                    .selected_text(bits_label(&r.bits))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut r.bits, "same".to_string(), bits_label("same"));
                        for b in BIT_DEPTHS {
                            ui.selectable_value(&mut r.bits, b.to_string(), bits_label(b));
                        }
                    })
                    .response
                    .help("render.bits");
                ui.end_row();
                ui.label("Sample rate").help("render.rate");
                rate_combo(ui, "render-rate", &mut r.rate, true).help("render.rate");
                ui.end_row();
                ui.label("Dither").help("render.dither");
                egui::ComboBox::from_id_salt("render-dither")
                    .selected_text(r.dither.name())
                    .show_ui(ui, |ui| {
                        for d in Dither::ALL {
                            ui.selectable_value(&mut r.dither, d, d.name());
                        }
                    })
                    .response
                    .help("render.dither");
                ui.end_row();
            });
            ui.weak(
                "16-bit / 44.1 kHz is CD audio: splits land on CD sector boundaries. Dither applies when going to \
                 fewer bits; \"shaped\" pushes its noise above 15 kHz.",
            );

            ui.separator();
            help::section(ui, "Where and what", "render.output");
            let folder = self.render_folder();
            let r = &mut self.render;
            ui.horizontal(|ui| {
                ui.label("Output folder:").help("render.out_dir");
                ui.monospace(folder.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
                if ui.button("Choose…").help("render.out_dir").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        r.out_dir = Some(d);
                    }
                }
                if r.out_dir.is_some() && ui.button("Use a new folder next to the recording").clicked() {
                    r.out_dir = None;
                }
            });
            ui.horizontal(|ui| {
                ui.label("File names").help("render.file_names");
                ui.add(egui::TextEdit::singleline(&mut r.pattern).desired_width(160.0)).help("render.file_names");
                ui.weak("%n track number, %t title, %p performer");
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut r.tags, "Write tags from Show info").help("render.tags");
                ui.add_enabled(r.format == OutputFormat::Flac, egui::Checkbox::new(&mut r.ffp, ".ffp"))
                    .help("render.ffp");
                ui.checkbox(&mut r.md5, ".md5").help("render.md5");
                ui.checkbox(&mut r.info, "Info file").help("render.info");
                ui.checkbox(&mut r.cue, "Cue sheet").help("render.cue");
                ui.checkbox(&mut r.save_project, "Save the project with the tracks").help("render.save_project");
                ui.checkbox(&mut r.overwrite, "Replace files already there").help("render.overwrite");
                // FLAC always keeps it; WAV only when asked (see render.md#recorder-metadata).
                if r.format == OutputFormat::Wav {
                    ui.checkbox(&mut r.bwf_wav, "Keep recorder metadata (BWF)").help("render.bwf");
                }
            });
        });
    }

    fn processing_summary(&self) -> String {
        let Ok(o) = self.process_options() else { return "check the Editor's processing".into() };
        let mut parts = Vec::new();
        if o.mixer.is_some() {
            parts.push("mixer".to_string());
        }
        if o.fade_in > 0.0 || o.fade_out > 0.0 {
            parts.push("fades".into());
        }
        if !o.eq.is_empty() || o.mixer.as_ref().is_some_and(|m| m.tracks.iter().any(|t| !t.eq.is_empty())) {
            parts.push("EQ".into());
        }
        let plugins = o.plugins.iter().filter(|p| !p.bypass).count()
            + o.mixer
                .as_ref()
                .map_or(0, |m| m.tracks.iter().map(|t| t.plugins.iter().filter(|p| !p.bypass).count()).sum());
        if plugins > 0 {
            parts.push(format!("{plugins} plugin{}", if plugins == 1 { "" } else { "s" }));
        }
        if o.recenter.is_some() {
            parts.push("recentering".into());
        }
        if o.width.is_some_and(|w| w != 1.0) {
            parts.push("stereo width".into());
        }
        if let Some(n) = o.normalize {
            parts.push(format!("normalize to {n}"));
        }
        if o.gain_db != 0.0 {
            parts.push(format!("{:+.1} dB", o.gain_db));
        }
        if parts.is_empty() {
            "none: the audio as recorded".into()
        } else {
            parts.join(", ")
        }
    }

    /// Why Render can't run now, if it can't.
    /// The track files Render will write into `folder`, from the splits'
    /// names and the file name pattern.
    fn planned_dests(&self, folder: &std::path::Path) -> Vec<PathBuf> {
        let (_, titles, performers) = self.editor.splits();
        shared::track_paths(folder, &self.render.pattern, &titles, &performers, &self.show.artist, self.render.format)
    }

    fn render_problem(&self) -> Option<String> {
        if let Err(e) = self.process_options() {
            return Some(format!("Editor: {e}"));
        }
        if let Err(e) = self.render.sample().map(|_| ()).and(self.render.rate().map(|_| ())) {
            return Some(e);
        }
        if self.editor.source_format().is_none() {
            return Some("The recording isn't open in the Editor (see the Editor tab for why).".into());
        }
        let fmt = self.planned_output_format()?;
        if fmt.float && !self.render.format.holds_float() {
            return Some(format!("{} can't hold 32-bit float audio: pick 16 or 24 bits", self.render.format.label()));
        }
        if self.editor.planned_tracks().len() > 99 && fmt.is_cd_quality() {
            return Some("A CD holds at most 99 tracks.".into());
        }
        if self.render.info && self.show.style.discs && !self.show.allow_overfull {
            let info = self.show.info(self.current_profile(), &self.editor.planned_tracks(), None, None);
            if let Some((d, f)) = info.overfull_discs().first() {
                return Some(format!(
                    "Disc {d} runs {} and won't fit on a {}-minute CD-R: move a disc break on Show info, or tick \"Allow discs that are too long\" there.",
                    taper_core::infofile::frames_length(*f),
                    self.show.style.disc_minutes
                ));
            }
        }
        if !self.render.overwrite {
            let folder = self.render_folder()?;
            if let Some(there) = self.planned_dests(&folder).iter().find(|d| d.exists()) {
                return Some(format!(
                    "{} is already in the output folder: tick \"Replace files already there\" or choose another folder.",
                    there.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
        None
    }

    /// Render in the background: the same steps as `taper render` on the
    /// project these settings make.
    fn start_render(&mut self, ctx: &egui::Context) {
        if let Err(e) = self.process_options() {
            self.status = e;
            return;
        }
        self.capture_plugin_states();
        let project = self.project(None);
        let profile = self.current_profile().cloned();
        self.start(ctx, "Render", move |r| {
            let res = shared::render(
                &project,
                profile.as_ref(),
                |n| match n {
                    Note::Step(m) => r.line(m),
                    Note::Done(m) => r.line(format!("OK      {m}")),
                    Note::Failed(m) => r.line(format!("FAILED  {m}")),
                },
                |_: Phase, done, total| {
                    if r.cancelled() {
                        return Err(taper_core::Error::msg("stopped"));
                    }
                    // Measuring, when it happens, is the first pass of two.
                    r.progress((done / 1024) as usize, (total / 1024).max(1) as usize);
                    Ok(())
                },
            );
            match res {
                Ok(rep) => {
                    r.line(format!("{} tracks written to {}", rep.tracks.len(), rep.folder.display()));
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

/// The MP3 mode picker, shared with Tools' Convert.
pub(crate) fn mp3_combo(ui: &mut egui::Ui, id: &str, v: &mut String) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(v.clone())
        .show_ui(ui, |ui| {
            for m in ["V0", "V1", "V2", "V3", "V4", "V5", "320", "256", "192", "128"] {
                ui.selectable_value(v, m.to_string(), m);
            }
        })
        .response
        .help("convert.mp3");
}

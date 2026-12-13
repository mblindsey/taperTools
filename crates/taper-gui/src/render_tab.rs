//! The Render tab: the last step. The recording as set up in the Editor
//! (its files joined, its processing, its splits) and the details from Show
//! info become new files: the tracks in the chosen format, their tags, and
//! when asked checksums, a cue sheet, the info file and the project.
//! The source files are only read.

use super::*;
use taper_core::dsp::Dither;
use taper_core::naming::{self, NameParts};
use taper_core::project::{self as shared, Note, RenderSettings as SavedRender, Show as SavedShow};
use taper_core::render::Phase;
use taper_core::PcmFormat;

pub(crate) struct RenderState {
    pub format: OutputFormat,
    pub flac_level: u32,
    pub mp3: String,
    pub vorbis_q: f32,
    pub opus_kbps: u32,
    pub aac_kbps: u32,
    /// "same", "16", "24", "32" or "32f".
    pub bits: String,
    /// Empty for the recording's own rate.
    pub rate: String,
    pub dither: Dither,
    /// The exact folder the tracks go in, when one was set (`taper render
    /// --dir`); `None` makes a folder named by `naming` in `save_in`.
    pub out_dir: Option<PathBuf>,
    /// Where the show folder is made; `None` is next to the recording.
    pub save_in: Option<PathBuf>,
    /// How the show folder and the tracks are named.
    pub naming: taper_core::naming::Naming,
    pub ffp: bool,
    pub md5: bool,
    pub cue: bool,
    pub info: bool,
    pub tags: bool,
    pub save_project: bool,
    pub overwrite: bool,
    /// Keep recorder metadata in WAV output too (Broadcast WAV).
    pub bwf_wav: bool,
    /// Write Show info's cover and photos into the show folder.
    pub photos: bool,
    /// Keep photos full size (not shrunk to 1000 pixels).
    pub photos_full_size: bool,
    /// Keep where each photo was taken.
    pub photos_keep_location: bool,
    /// Render only the tracks in `picked`, not all of them. Not saved in
    /// projects: a project always renders the whole show.
    pub pick: bool,
    /// The tracks picked, by where they start (the split's frame), so a
    /// pick follows its track when splits are added or removed elsewhere.
    pub picked: std::collections::BTreeSet<u64>,
    /// The track files Render wrote in this session (canonical paths). A file the next render
    /// would write over is then the user's own last render, not someone
    /// else's file: Render still won't replace it unless "Replace files
    /// already there" is ticked, but says so as a note, not as an error.
    pub written: std::collections::HashSet<PathBuf>,
}

/// The bit depths offered, as kept in settings and projects ("32" is
/// integer, "32f" floating point).
pub(crate) const BIT_DEPTHS: [&str; 4] = ["16", "24", "32", "32f"];

/// A bit depth from `BIT_DEPTHS` as (bits, float), as
/// `OutputFormat::bit_depths` lists them.
fn bits_of(b: &str) -> (u16, bool) {
    match b.strip_suffix('f') {
        Some(n) => (n.parse().unwrap_or(0), true),
        None => (b.parse().unwrap_or(0), false),
    }
}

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

    /// The show's part of every file and folder name, with `{format}` from
    /// the format the tracks will be written in.
    pub(crate) fn name_parts(&self) -> NameParts {
        let bits = self.planned_output_format().map(|f| f.bits_per_sample);
        SavedShow::from(&self.show).name_parts(shared::format_tag(self.render.format, bits))
    }

    /// The folder Render writes to: the one set with `taper render --dir`,
    /// or a folder named by the folder pattern in "Save in" (next to the
    /// recording unless another place was chosen).
    pub(crate) fn render_folder(&self) -> Option<PathBuf> {
        if let Some(d) = &self.render.out_dir {
            return Some(d.clone());
        }
        let first = self.editor.recording().first()?;
        let name = self.render.naming.folder(&self.name_parts());
        if name.is_empty() {
            return Some(shared::default_folder(first, &SavedShow::from(&self.show), self.render.format));
        }
        let parent = self.render.save_in.clone().or_else(|| first.parent().map(Path::to_path_buf)).unwrap_or_default();
        Some(parent.join(name))
    }

    /// The name Render gives the info file, checksums and photos
    /// (`wgb2026-12-09`): the folder's, less its format, or the chosen
    /// folder's own name.
    pub(crate) fn photo_base(&self) -> String {
        let named = self.render.naming.side_files(&self.name_parts());
        if self.render.out_dir.is_none() && !named.is_empty() {
            return named;
        }
        self.render_folder()
            .and_then(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "show".into())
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
            self.pick_tracks(ui, &tracks);

            ui.separator();
            help::section(ui, "File format", "render.format");
            let r = &mut self.render;
            egui::Grid::new("render-format").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                let l = ui.label("Format").help("render.format");
                egui::ComboBox::from_id_salt("render-fmt")
                    .selected_text(r.format.label())
                    .show_ui(ui, |ui| {
                        for f in FORMATS {
                            match f.unavailable() {
                                None => {
                                    ui.selectable_value(&mut r.format, f, f.label());
                                }
                                Some(why) => {
                                    ui.add_enabled(false, egui::Button::selectable(r.format == f, f.label()))
                                        .on_disabled_hover_text(why);
                                }
                            }
                        }
                    })
                    .response
                    .labelled_by(l.id)
                    .help("render.format");
                ui.end_row();
                match r.format {
                    OutputFormat::Flac => {
                        let l = ui.label("FLAC level").help("convert.flac_level");
                        ui.add(egui::Slider::new(&mut r.flac_level, 0..=8))
                            .labelled_by(l.id)
                            .help("convert.flac_level");
                        ui.end_row();
                    }
                    OutputFormat::Mp3 => {
                        ui.label("MP3 mode").help("convert.mp3");
                        mp3_combo(ui, "render-mp3", &mut r.mp3);
                        ui.end_row();
                    }
                    OutputFormat::Ogg => {
                        let l = ui.label("Vorbis quality").help("convert.vorbis");
                        ui.add(egui::Slider::new(&mut r.vorbis_q, -1.0..=10.0).step_by(0.5))
                            .labelled_by(l.id)
                            .help("convert.vorbis");
                        ui.end_row();
                    }
                    OutputFormat::Opus => {
                        let l = ui.label("Opus kbps").help("convert.opus");
                        ui.add(egui::Slider::new(&mut r.opus_kbps, 32..=510)).labelled_by(l.id).help("convert.opus");
                        ui.end_row();
                    }
                    OutputFormat::Aac => {
                        ui.label("AAC kbps").help("convert.aac");
                        aac_combo(ui, "render-aac", &mut r.aac_kbps);
                        ui.end_row();
                    }
                    _ => {}
                }
                // Only the settings that apply to the format are shown. The
                // rest keep their values for going back to a format they
                // apply to, and take no effect meanwhile (see
                // `RenderSettings::sample`, `rate` and `dither`): lossy
                // encoders take the audio as float, so they have no bit depth
                // or dither, and Opus always runs at 48 kHz.
                let depths = r.format.bit_depths();
                if !depths.is_empty() {
                    let l = ui.label("Bit depth").help("render.bits");
                    egui::ComboBox::from_id_salt("render-bits")
                        .selected_text(bits_label(&r.bits))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut r.bits, "same".to_string(), bits_label("same"));
                            for b in BIT_DEPTHS.into_iter().filter(|b| depths.contains(&bits_of(b))) {
                                ui.selectable_value(&mut r.bits, b.to_string(), bits_label(b));
                            }
                        })
                        .response
                        .labelled_by(l.id).help("render.bits");
                    ui.end_row();
                }
                if r.format.has_rate_choice() {
                    let l = ui.label("Sample rate").help("render.rate");
                    rate_combo(ui, "render-rate", &mut r.rate, true).labelled_by(l.id).help("render.rate");
                    ui.end_row();
                }
                if !depths.is_empty() {
                    let l = ui.label("Dither").help("render.dither");
                    egui::ComboBox::from_id_salt("render-dither")
                        .selected_text(r.dither.name())
                        .show_ui(ui, |ui| {
                            for d in Dither::ALL {
                                ui.selectable_value(&mut r.dither, d, d.name());
                            }
                        })
                        .response
                        .labelled_by(l.id).help("render.dither");
                    ui.end_row();
                }
            });
            if r.format.is_lossy() {
                ui.weak(format!(
                    "{} is lossy, for listening copies: the encoder takes the audio at full precision, so there's no \
                     bit depth or dither to choose{}.",
                    r.format.label(),
                    if r.format.has_rate_choice() { "" } else { ", and Opus always runs at 48 kHz" }
                ));
            } else {
                ui.weak(
                    "16-bit / 44.1 kHz is CD audio: splits land on CD sector boundaries. Dither matters going to 16-bit; \
                     going to 24-bit it's optional (inaudible either way).",
                );
            }

            ui.separator();
            help::section(ui, "Where and what", "render.output");
            let folder = self.render_folder();
            let dests = folder.as_ref().map(|f| self.planned_dests(f)).unwrap_or_default();
            let (errors, warnings) = shared::name_problems(&self.render.naming, &dests);
            let first = self.editor.recording().first().and_then(|f| f.parent()).map(Path::to_path_buf);
            let parts = self.name_parts();
            let r = &mut self.render;
            egui::Grid::new("render-where").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                if let Some(d) = r.out_dir.clone() {
                    ui.label("Output folder").help("render.out_dir");
                    ui.horizontal(|ui| {
                        ui.monospace(d.display().to_string());
                        if ui.button("Use a named folder instead").help("render.out_dir").clicked() {
                            r.out_dir = None;
                        }
                    });
                    ui.end_row();
                } else {
                    ui.label("Save in").help("render.save_in");
                    ui.horizontal(|ui| {
                        let shown = r.save_in.clone().or(first.clone());
                        ui.monospace(shown.map(|p| p.display().to_string()).unwrap_or_default());
                        if ui.button("Choose…").help("render.save_in").clicked() {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                r.save_in = Some(d);
                            }
                        }
                        if r.save_in.is_some() && ui.button("Next to the recording").help("render.save_in").clicked() {
                            r.save_in = None;
                        }
                    });
                    ui.end_row();
                    let l = ui.label("Folder name").help("render.folder_names");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut r.naming.folder_names).desired_width(220.0))
                            .labelled_by(l.id)
                            .help("render.folder_names");
                        egui::ComboBox::from_id_salt("render-folder-preset")
                            .selected_text("Presets")
                            .show_ui(ui, |ui| {
                                for (pat, etree) in
                                    [(naming::DEFAULT_FOLDER_NAMES, false), (naming::FORMAT_FOLDER_NAMES, true)]
                                {
                                    let mut label = preset_preview(&r.naming, pat, &parts);
                                    if etree {
                                        label.push_str(" (etree)");
                                    }
                                    ui.selectable_value(&mut r.naming.folder_names, pat.to_string(), label)
                                        .on_hover_text(pat);
                                }
                            })
                            .response
                            .accessible_name("Folder name presets")
                            .help("render.folder_names");
                    });
                    ui.end_row();
                }
                let l = ui.label("File names").help("render.file_names");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut r.naming.file_names).desired_width(220.0))
                        .labelled_by(l.id)
                        .help("render.file_names");
                    if ui.button("Standard").help("render.file_names").clicked() {
                        r.naming.file_names = naming::DEFAULT_FILE_NAMES.into();
                    }
                    ui.checkbox(&mut r.naming.set_numbers, "Set numbers in file names").help("render.set_numbers");
                });
                ui.end_row();
            });
            ui.horizontal_wrapped(|ui| {
                ui.weak("Wildcards:");
                for (w, what) in naming::WILDCARDS {
                    ui.weak(w).on_hover_text(what);
                }
            });
            // What the names come out as, before anything is written.
            if let Some(f) = &folder {
                let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Makes").help("render.file_names");
                    ui.monospace(format!("{}/", name(f)));
                    match dests.as_slice() {
                        [] => {}
                        [one] => {
                            ui.monospace(name(one));
                        }
                        [a, .., b] => {
                            ui.monospace(format!("{} … {}", name(a), name(b)));
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                let name = self.selected_profile.clone();
                if ui
                    .add_enabled(name.is_some(), egui::Button::new("Save as the profile's names"))
                    .help("render.save_naming")
                    .clicked()
                {
                    let naming = self.render.naming.clone();
                    if let Some(p) = name.as_deref().and_then(|n| self.store.profiles.iter_mut().find(|p| p.name == n))
                    {
                        p.naming = Some(naming);
                        self.status = match self.store.save() {
                            Ok(()) => {
                                format!("Saved the file and folder names in {}", name.clone().unwrap_or_default())
                            }
                            Err(e) => format!("Could not save: {e}"),
                        };
                    }
                }
                ui.label("Title case in file names").help("render.title_case");
                let tc = &mut self.render.naming.title_case;
                ui.selectable_value(tc, naming::TitleCase::Lower, "lowercase").help("render.title_case");
                ui.selectable_value(tc, naming::TitleCase::AsTyped, "as typed").help("render.title_case");
                ui.checkbox(&mut self.render.naming.two_digit_year, "Two-digit years").help("render.two_digit_year");
            });
            for e in &errors {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            for w in &warnings {
                ui.colored_label(ui.visuals().warn_fg_color, w);
            }
            let photo_count = usize::from(self.show.cover.is_some()) + self.show.photos.len();
            let photo_base = taper_core::upload::photos::safe_base(&self.photo_base());
            let r = &mut self.render;
            ui.horizontal_wrapped(|ui| {
                // Like the format's settings above, a box that doesn't apply
                // is hidden, keeping its tick for a format it applies to.
                if r.format.holds_tags() {
                    ui.checkbox(&mut r.tags, "Write tags from Show info").help("render.tags");
                }
                if r.format == OutputFormat::Flac {
                    ui.checkbox(&mut r.ffp, ".ffp").help("render.ffp");
                }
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
            // Show info's photos, when there are any.
            if photo_count > 0 {
                ui.horizontal_wrapped(|ui| {
                    let label =
                        if photo_count == 1 { "Show photo (the cover)".to_string() } else { format!("Show photos ({photo_count})") };
                    ui.checkbox(&mut r.photos, label).help("render.photos");
                    if r.photos {
                        let mut shrink = !r.photos_full_size;
                        if ui
                            .checkbox(
                                &mut shrink,
                                format!("Shrink to {} pixels", taper_core::upload::photos::MAX_SIDE),
                            )
                            .help("render.photo_shrink")
                            .changed()
                        {
                            r.photos_full_size = !shrink;
                        }
                        let mut remove = !r.photos_keep_location;
                        if ui
                            .checkbox(&mut remove, "Remove where each was taken (GPS)")
                            .help("render.photo_location")
                            .changed()
                        {
                            r.photos_keep_location = !remove;
                        }
                    }
                });
                if r.photos {
                    let more = if photo_count > 1 { format!(", then {photo_base}_photo01.jpg and on") } else { String::new() };
                    let picked = if r.pick { " Not written when you render only the tracks you pick." } else { "" };
                    ui.weak(format!("Written as {photo_base}_cover.jpg{more}.{picked}"));
                }
            }
        });
    }

    /// "All tracks" or "Only the tracks I pick", and with the latter, the
    /// show's tracks to tick: number, title, length, set and file name.
    fn pick_tracks(&mut self, ui: &mut egui::Ui, tracks: &[shared::PlannedTrack]) {
        let n = tracks.len();
        ui.horizontal(|ui| {
            ui.label("Render").help("render.pick");
            let all = if n == 1 { "The track".to_string() } else { format!("All {n} tracks") };
            ui.radio_value(&mut self.render.pick, false, all).help("render.pick");
            ui.radio_value(&mut self.render.pick, true, "Only the tracks I pick").help("render.pick");
        });
        if !self.render.pick {
            return;
        }
        // A pick whose split was moved or deleted is dropped.
        let starts: Vec<u64> = self.editor.marks.iter().map(|m| m.frame).collect();
        self.render.picked.retain(|f| starts.contains(f));
        let dests = self.render_folder().map(|f| self.planned_dests(&f)).unwrap_or_default();
        let picked = &mut self.render.picked;
        ui.horizontal(|ui| {
            if ui.button("All").help("render.pick").clicked() {
                picked.extend(starts.iter().copied());
            }
            if ui.button("None").help("render.pick").clicked() {
                picked.clear();
            }
            ui.weak(format!("{} of {n} picked", picked.len()));
        });
        let mut last_set = None;
        egui::ScrollArea::vertical().id_salt("render-pick-list").max_height(260.0).show(ui, |ui| {
            egui::Grid::new("render-pick").num_columns(4).striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
                for (i, (t, start)) in tracks.iter().zip(&starts).enumerate() {
                    let mut on = picked.contains(start);
                    let title = if t.title.trim().is_empty() { "(no title)" } else { t.title.trim() };
                    if ui.checkbox(&mut on, format!("{:02}  {title}", i + 1)).help("render.pick").changed() {
                        if on {
                            picked.insert(*start);
                        } else {
                            picked.remove(start);
                        }
                    }
                    ui.monospace(taper_core::infofile::length(t.seconds));
                    // The set, where it changes.
                    let set = t.set.trim();
                    ui.weak(if last_set != Some(set) { set } else { "" });
                    last_set = Some(set);
                    let file = dests.get(i).and_then(|d| d.file_name()).map(|f| f.to_string_lossy().into_owned());
                    ui.weak(file.unwrap_or_default());
                    ui.end_row();
                }
            });
        });
    }

    /// The tracks to write, by their place in the show (`None` for all).
    fn picked_tracks(&self, marks: &[shared::Mark]) -> Option<Vec<usize>> {
        self.render.pick.then(|| {
            marks.iter().enumerate().filter(|(_, m)| self.render.picked.contains(&m.frame)).map(|(i, _)| i).collect()
        })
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

    /// The track files Render will write into `folder`, from the name
    /// patterns, the show's sets and discs and the splits' titles.
    pub(crate) fn planned_dests(&self, folder: &std::path::Path) -> Vec<PathBuf> {
        let info = self.show.info(self.current_profile(), &self.editor.planned_tracks(), Default::default());
        let tracks = shared::track_parts(&self.render.naming, &info);
        shared::track_paths(folder, &self.render.naming, &self.name_parts(), &tracks, self.render.format)
    }

    /// Why Render can't run now, if it can't.
    pub(crate) fn render_problem(&self) -> Option<String> {
        if let Some(why) = self.render.format.unavailable() {
            return Some(format!("{why}."));
        }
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
        if let Some(e) = SavedRender::from(&self.render).depth_problem(fmt) {
            return Some(e);
        }
        if self.editor.planned_tracks().len() > 99 && fmt.is_cd_quality() {
            return Some("A CD holds at most 99 tracks.".into());
        }
        if self.render.info && self.show.style.discs && !self.show.allow_overfull {
            let info = self.show.info(self.current_profile(), &self.editor.planned_tracks(), Default::default());
            if let Some((d, f)) = info.overfull_discs().first() {
                return Some(format!(
                    "Disc {d} runs {} and won't fit on a {}-minute CD-R: move a disc break on Show info, or tick \"Allow discs that are too long\" there.",
                    taper_core::infofile::frames_length(*f),
                    self.show.style.disc_minutes
                ));
            }
        }
        if let Some(folder) = self.render_folder() {
            if let Some(e) = shared::name_problems(&self.render.naming, &self.planned_dests(&folder)).0.first() {
                return Some(e.clone());
            }
        }
        let only = self.picked_tracks(&self.editor.marks);
        if only.as_ref().is_some_and(Vec::is_empty) {
            return Some("No tracks picked: tick the ones to render, or choose all of them.".into());
        }
        if let Some(there) = self.existing_dest() {
            let name = there.file_name().unwrap_or_default().to_string_lossy().into_owned();
            return Some(if self.wrote(&there) {
                format!(
                    "Rendered: {name} and the other tracks are in the output folder. To render again, tick \"Replace files already there\" or choose another folder."
                )
            } else {
                format!("{name} is already in the output folder: tick \"Replace files already there\" or choose another folder.")
            });
        }
        None
    }

    /// The first track file Render would write that is already there, when
    /// "Replace files already there" is off.
    fn existing_dest(&self) -> Option<PathBuf> {
        if self.render.overwrite {
            return None;
        }
        let only = self.picked_tracks(&self.editor.marks);
        let folder = self.render_folder()?;
        let dests = self.planned_dests(&folder);
        let mut writes = dests.into_iter().enumerate().filter(|(i, _)| only.as_ref().map_or(true, |o| o.contains(i)));
        writes.find(|(_, d)| d.exists()).map(|(_, d)| d)
    }

    /// Render is held back only by track files this session's own render
    /// wrote (see `RenderState::written`), not by anyone else's files.
    pub(crate) fn blocked_by_own_render(&self) -> bool {
        self.existing_dest().is_some_and(|d| self.wrote(&d))
    }

    /// This session's render wrote `path`. Both sides are compared as the
    /// file system names them, so a folder spelled another way (case or
    /// separators on Windows, a link elsewhere) still matches.
    fn wrote(&self, path: &Path) -> bool {
        std::fs::canonicalize(path).is_ok_and(|p| self.render.written.contains(&p))
    }

    /// Render in the background: the same steps as `taper render` on the
    /// project these settings make.
    pub(crate) fn start_render(&mut self, ctx: &egui::Context) {
        if let Err(e) = self.process_options() {
            self.status = e;
            return;
        }
        self.capture_plugin_states();
        let project = self.project(None);
        let only = self.picked_tracks(&project.marks());
        let profile = self.current_profile().cloned();
        self.start(ctx, "Render", move |r| {
            // Progress counts frames at the output rate: the window shows
            // them as audio time and the speed as "× real time".
            let rate = project
                .render_options()
                .ok()
                .and_then(|o| taper_core::render::output_format(&project.recording.layout, &o).ok())
                .map_or(0, |f| f.sample_rate);
            let tracks = project.marks().len();
            let mut last = None;
            let res = shared::render_tracks(
                &project,
                profile.as_ref(),
                only.as_deref(),
                |n| match n {
                    Note::Step(m) => r.line(m),
                    Note::Done(m) => r.line(format!("OK      {m}")),
                    Note::Failed(m) => r.line(format!("FAILED  {m}")),
                },
                |phase: Phase, done, total| {
                    if r.cancelled() {
                        return Err(taper_core::Error::msg("stopped"));
                    }
                    if last != Some(phase) {
                        last = Some(phase);
                        // Measuring, when it happens, is the first pass of two.
                        r.stage(match phase {
                            Phase::Measuring => "Measuring levels (pass 1 of 2)".to_string(),
                            Phase::Writing(i) => format!("Writing track {} of {tracks}", i + 1),
                            Phase::Passing(i) => format!("Passing track {} of {tracks} (not picked)", i + 1),
                            Phase::Cutting(i) => format!("Passing the set break cut out before track {}", i + 1),
                        });
                    }
                    if rate > 0 {
                        r.frames(done, total, rate);
                    } else {
                        r.progress(done as usize, total as usize);
                    }
                    Ok(())
                },
            );
            match res {
                Ok(rep) => {
                    r.line(format!("{} tracks written to {}", rep.tracks.len(), rep.folder.display()));
                    r.send(Msg::Rendered(rep.tracks.iter().map(|t| t.path.clone()).collect()));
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
/// The AAC bit rates this system's encoder offers (see `taper_core::aac`).
pub(crate) fn aac_combo(ui: &mut egui::Ui, id: &str, v: &mut u32) {
    *v = taper_core::aac::bit_rate(*v);
    egui::ComboBox::from_id_salt(id)
        .selected_text(format!("{v} kbps"))
        .show_ui(ui, |ui| {
            for &k in taper_core::aac::BIT_RATES {
                ui.selectable_value(v, k, format!("{k} kbps"));
            }
        })
        .response
        .help("convert.aac");
}

pub(crate) fn mp3_combo(ui: &mut egui::Ui, id: &str, v: &mut String) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(v.clone())
        .show_ui(ui, |ui| {
            for m in ["V0", "V1", "V2", "V3", "V4", "V5", "320", "256", "192", "128"] {
                ui.selectable_value(v, m.to_string(), m);
            }
        })
        .response
        .accessible_name("MP3 mode")
        .help("convert.mp3");
}

/// What a folder preset names this show's folder, for the Presets list:
/// `wgb2026-12-09` for a show with an abbreviation and a date on Show info.
/// Until both are filled in, the pattern itself (`{abbr}{date}{extra}`), so
/// the list never shows another band's name as if it were this show's.
fn preset_preview(current: &naming::Naming, pattern: &str, parts: &NameParts) -> String {
    if parts.abbr.trim().is_empty() || parts.date.is_none() {
        return pattern.to_string();
    }
    let preset = naming::Naming { folder_names: pattern.to_string(), ..current.clone() };
    preset.folder(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use taper_core::naming::{Naming, ShowDate};

    #[test]
    fn presets_preview_this_show_or_their_pattern() {
        let n = Naming::default();
        let wgb = NameParts {
            abbr: "wgb".into(),
            date: ShowDate::parse("2026-12-09"),
            format: "flac24".into(),
            ..NameParts::default()
        };
        assert_eq!(preset_preview(&n, naming::DEFAULT_FOLDER_NAMES, &wgb), "wgb2026-12-09");
        assert_eq!(preset_preview(&n, naming::FORMAT_FOLDER_NAMES, &wgb), "wgb2026-12-09.flac24");
        // No band or no date yet: the pattern, not someone else's show.
        let no_date = NameParts { date: None, ..wgb.clone() };
        assert_eq!(preset_preview(&n, naming::DEFAULT_FOLDER_NAMES, &no_date), "{abbr}{date}{extra}");
        let no_band = NameParts { abbr: String::new(), ..wgb };
        assert_eq!(preset_preview(&n, naming::FORMAT_FOLDER_NAMES, &no_band), "{abbr}{date}{extra}.{format}");
    }
}

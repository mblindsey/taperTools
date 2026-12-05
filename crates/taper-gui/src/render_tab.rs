//! The Render tab: the last step. The recording as set up in the Editor
//! (its files joined, its processing, its splits) and the details from Show
//! info become new files: the tracks in the chosen format, their tags, and
//! when asked checksums, a cue sheet, the info file and the project.
//! The source files are only read.

use super::*;
use taper_core::dsp::Dither;
use taper_core::ops::SplitNames;
use taper_core::render::{self, Phase};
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
}

impl Default for RenderState {
    fn default() -> Self {
        RenderState {
            format: OutputFormat::Flac,
            flac_level: 8,
            mp3: "V0".into(),
            vorbis_q: 6.0,
            opus_kbps: 160,
            bits: "same".into(),
            rate: String::new(),
            dither: Dither::Tpdf,
            out_dir: None,
            pattern: "%n %t".into(),
            ffp: true,
            md5: false,
            cue: false,
            info: true,
            tags: true,
            save_project: true,
            overwrite: false,
        }
    }
}

/// Output formats offered, lossless first.
pub(crate) const FORMATS: [OutputFormat; 10] = [
    OutputFormat::Flac,
    OutputFormat::Wav,
    OutputFormat::Aiff,
    OutputFormat::WavPack,
    OutputFormat::Ape,
    OutputFormat::Shn,
    OutputFormat::Tta,
    OutputFormat::Mp3,
    OutputFormat::Ogg,
    OutputFormat::Opus,
];

impl RenderState {
    pub fn sample(&self) -> Result<Option<ops::SampleFormat>, String> {
        match self.bits.as_str() {
            "same" => Ok(None),
            b => b.parse::<ops::SampleFormat>().map(Some),
        }
    }

    pub fn rate(&self) -> Result<Option<u32>, String> {
        match self.rate.trim() {
            "" => Ok(None),
            r => r.parse::<u32>().map(Some).map_err(|_| format!("bad sample rate {r:?}")),
        }
    }

    pub fn spec(&self, dir: Option<PathBuf>) -> OutputSpec {
        let mut spec = OutputSpec { format: self.format, dir, overwrite: self.overwrite, ..Default::default() };
        spec.write.flac.level = self.flac_level;
        spec.write.lossy.mp3 = self.mp3.parse::<Mp3Mode>().unwrap_or(Mp3Mode::Vbr(0));
        spec.write.lossy.vorbis_quality = self.vorbis_q;
        spec.write.lossy.opus_kbps = self.opus_kbps;
        spec
    }

    /// The info file's format line for audio written as `fmt`.
    pub fn format_line(&self, fmt: Option<PcmFormat>) -> Option<String> {
        let f = fmt?;
        let rate = f.sample_rate as f64 / 1000.0;
        let rate = if rate.fract() == 0.0 { format!("{rate:.0}") } else { format!("{rate:.1}") };
        let depth = if self.format.is_lossy() {
            String::new()
        } else {
            format!("{}-bit{} / ", f.bits_per_sample, if f.float { " float" } else { "" })
        };
        Some(format!(
            "{}, {depth}{rate} kHz, {} channel{}",
            self.format.extension().to_uppercase(),
            f.channels,
            if f.channels == 1 { "" } else { "s" }
        ))
    }
}

/// A cue sheet for tracks in separate files (one FILE each).
fn tracks_cue(title: Option<&str>, performer: Option<&str>, files: &[(String, String, Option<String>)]) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "'"));
    let mut out = String::new();
    if let Some(p) = performer {
        out.push_str(&format!("PERFORMER {}\n", q(p)));
    }
    if let Some(t) = title {
        out.push_str(&format!("TITLE {}\n", q(t)));
    }
    for (i, (file, title, perf)) in files.iter().enumerate() {
        out.push_str(&format!("FILE {} WAVE\n  TRACK {:02} AUDIO\n", q(file), i + 1));
        if !title.trim().is_empty() {
            out.push_str(&format!("    TITLE {}\n", q(title)));
        }
        if let Some(p) = perf {
            out.push_str(&format!("    PERFORMER {}\n", q(p)));
        }
        out.push_str("    INDEX 01 00:00:00\n");
    }
    out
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
        let first = self.editor.recording().first()?.clone();
        let parent = first.parent().map(Path::to_path_buf).unwrap_or_default();
        let s = &self.show;
        let name = [s.date.trim(), s.artist.trim(), s.venue.trim()]
            .iter()
            .filter(|v| !v.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let name = if name.is_empty() {
            format!("{} tracks", first.file_stem().unwrap_or_default().to_string_lossy())
        } else {
            name
        };
        Some(parent.join(ops::sanitize_file_name(&format!("{name} {}", self.render.format.extension()))))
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
                    .selected_text(r.format.extension().to_uppercase())
                    .show_ui(ui, |ui| {
                        for f in FORMATS {
                            ui.selectable_value(&mut r.format, f, f.extension().to_uppercase());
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
                    .selected_text(if r.bits == "same" { "as recorded".to_string() } else { r.bits.clone() })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut r.bits, "same".to_string(), "as recorded");
                        for b in ["16", "24", "32", "32f"] {
                            ui.selectable_value(&mut r.bits, b.to_string(), b);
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
        let names = SplitNames {
            pattern: if self.render.pattern.trim().is_empty() { "%n".into() } else { self.render.pattern.clone() },
            // A segue mark ("Scarlet Begonias >") stays in the tags but not the file name.
            titles: titles.iter().map(|t| opt(t.trim_end().trim_end_matches('>'))).collect(),
            performers: performers.iter().map(|p| opt(p).or_else(|| opt(&self.show.artist))).collect(),
            first: 1,
        };
        let ext = self.render.format.extension();
        (0..titles.len()).map(|i| folder.join(format!("{}.{ext}", names.name(i)))).collect()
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
            return Some(format!(
                "{} can't hold 32-bit float audio: pick 16 or 24 bits",
                self.render.format.extension().to_uppercase()
            ));
        }
        if self.editor.planned_tracks().len() > 99 && fmt.is_cd_quality() {
            return Some("A CD holds at most 99 tracks.".into());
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

    fn start_render(&mut self, ctx: &egui::Context) {
        let Some(folder) = self.render_folder() else { return };
        let mut opts = match self.process_options() {
            Ok(o) => o,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        opts.sample = self.render.sample().ok().flatten();
        opts.rate = self.render.rate().ok().flatten();
        opts.dither = self.render.dither;
        let rec = self.editor.recording().clone();
        opts.channels = rec.channels.clone();
        let (cuts, titles, performers) = self.editor.splits();
        let tag_titles: Vec<Option<String>> = titles.iter().map(|t| opt(t)).collect();
        let tag_performers: Vec<Option<String>> =
            performers.iter().map(|p| opt(p).or_else(|| opt(&self.show.artist))).collect();
        let spec = self.render.spec(Some(folder.clone()));
        let profile = self.current_profile().cloned();
        let base_tags = (self.render.tags).then(|| self.show.tags(profile.as_ref()));
        let cover = self.show.cover.clone().filter(|_| self.render.tags);
        let (ffp, md5) = (self.render.ffp && spec.format == OutputFormat::Flac, self.render.md5);
        let info = self.render.info.then(|| {
            let fmt = self.render.format_line(self.planned_output_format());
            (self.show.clone_for_info(), profile.clone(), fmt)
        });
        let cue = self.render.cue.then(|| (self.show.album_title(), opt(&self.show.artist)));
        let project = self.render.save_project.then(|| self.project_text());
        let project_name = self.project_file_name();
        let dests = self.planned_dests(&folder);
        self.start(ctx, "Render", move |r| {
            r.line(format!("Rendering {} track(s) into {}", dests.len(), folder.display()));
            let mut last_phase = None;
            let res = render::render(
                &rec.layout,
                &opts,
                &cuts,
                &spec,
                |i| dests[i].clone(),
                |phase, done, total| {
                    if r.cancelled() {
                        return Err(taper_core::Error::msg("stopped"));
                    }
                    if last_phase != Some(phase) {
                        last_phase = Some(phase);
                        match phase {
                            Phase::Measuring => r.line("Measuring levels…"),
                            Phase::Writing(i) => r.line(format!("Writing {}", dests[i].display())),
                        }
                    }
                    // Measuring is the first pass of two when it happens.
                    let (d, t) = (done / 1024, total / 1024);
                    r.progress(d as usize, t.max(1) as usize);
                    Ok(())
                },
            );
            let made = match res {
                Ok(m) => m,
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    return false;
                }
            };
            let mut ok = true;
            let rate = opts.rate.unwrap_or(0);
            for t in &made {
                let mut notes = vec![format!("gain {:+.2} dB", t.gain_db)];
                if let Some(l) = t.lufs {
                    notes.push(format!("{l:.1} LUFS"));
                }
                if let Some(p) = t.true_peak_db {
                    notes.push(format!("{p:+.1} dBTP"));
                }
                r.line(format!("OK      {}  {}", t.path.display(), notes.join(", ")));
            }
            // Tags: the show's details, then each track's own.
            if let Some(base) = base_tags {
                let mut base = base;
                if let Some(c) = &cover {
                    match tags::Cover::from_file(c) {
                        Ok(c) => base.cover = Some(c),
                        Err(e) => {
                            ok = false;
                            r.line(format!("FAILED  album art: {e}"));
                        }
                    }
                }
                let n = made.len() as u32;
                for (i, t) in made.iter().enumerate() {
                    if !tags::supported(&t.path) {
                        continue;
                    }
                    let mut set = base.clone();
                    set.title = tag_titles.get(i).cloned().flatten();
                    if let Some(p) = tag_performers.get(i).cloned().flatten() {
                        set.artist = Some(p);
                    }
                    set.track = Some(i as u32 + 1);
                    set.track_total = Some(n);
                    if let Err(e) = tags::write(&t.path, &set, WriteMode::Replace) {
                        ok = false;
                        r.line(format!("FAILED  tags for {}: {e}", t.path.display()));
                    }
                }
            }
            let written: Vec<PathBuf> = made.iter().map(|t| t.path.clone()).collect();
            write_folder_checksums(&r, &written, ffp, md5);
            let write = |path: PathBuf, text: String, what: &str| -> bool {
                if path.exists() && !spec.overwrite {
                    r.line(format!("FAILED  {} already exists (tick \"Replace files already there\")", path.display()));
                    return false;
                }
                match std::fs::write(&path, text) {
                    Ok(()) => {
                        r.line(format!("OK      wrote the {what} {}", path.display()));
                        true
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {}: {e}", path.display()));
                        false
                    }
                }
            };
            if let Some((title, performer)) = cue {
                let files: Vec<(String, String, Option<String>)> = made
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        (
                            t.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                            tag_titles.get(i).cloned().flatten().unwrap_or_default(),
                            tag_performers.get(i).cloned().flatten().filter(|p| Some(p) != performer.as_ref()),
                        )
                    })
                    .collect();
                let name = title.clone().unwrap_or_else(|| "tracks".into());
                let path = folder.join(format!("{}.cue", ops::sanitize_file_name(&name)));
                ok &= write(path, tracks_cue(title.as_deref(), performer.as_deref(), &files), "cue sheet");
            }
            if let Some((show, profile, fmt)) = info {
                let tracks: Vec<(String, f64)> = made
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let secs = audio::info(&t.path)
                            .map(|a| a.data_len as f64 / a.format.bytes_per_sec() as f64)
                            .unwrap_or(t.frames as f64 / rate.max(1) as f64);
                        (tag_titles.get(i).cloned().flatten().unwrap_or_default(), secs)
                    })
                    .collect();
                let mut info = show.info(profile.as_ref(), &tracks, fmt);
                for t in &mut info.tracks {
                    if let Some(m) = made.get(t.track as usize - 1) {
                        t.path = m.path.clone();
                    }
                }
                if let Ok(rd) = std::fs::read_dir(&folder) {
                    let mut found: Vec<PathBuf> = rd
                        .filter_map(|e| e.ok().map(|e| e.path()))
                        .filter(|p| taper_core::util::has_ext(p, &["ffp", "md5"]))
                        .collect();
                    natural_sort_paths(&mut found);
                    for p in found {
                        if let Ok(t) = std::fs::read_to_string(&p) {
                            info.checksums.push((p.file_name().unwrap_or_default().to_string_lossy().into_owned(), t));
                        }
                    }
                }
                ok &= write(infofile::default_path(&folder), info.render(), "info file");
            }
            if let Some(text) = project {
                // The project is always brought up to date: it's how this render is redone.
                match std::fs::write(folder.join(&project_name), text) {
                    Ok(()) => r.line(format!("OK      saved the project {}", folder.join(&project_name).display())),
                    Err(e) => r.line(format!("FAILED  project: {e}")),
                }
            }
            r.line(format!("{} tracks written to {}", made.len(), folder.display()));
            ok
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cue_for_separate_files() {
        let text = tracks_cue(
            Some("2024-05-04 The Hall"),
            Some("The Band"),
            &[
                ("01 Intro.flac".into(), "Intro".into(), None),
                ("02 Song.flac".into(), "Song \"A\"".into(), Some("Guest".into())),
            ],
        );
        assert!(text.starts_with("PERFORMER \"The Band\"\nTITLE \"2024-05-04 The Hall\"\n"));
        assert!(text.contains("FILE \"02 Song.flac\" WAVE\n  TRACK 02 AUDIO\n    TITLE \"Song 'A'\"\n    PERFORMER \"Guest\"\n    INDEX 01 00:00:00\n"));
    }
}

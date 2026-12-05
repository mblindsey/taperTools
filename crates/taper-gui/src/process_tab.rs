//! The Process tab (fades, EQ, normalization, dither) and the Polywav tab
//! (ISO tracks from multitrack recorder files).

use super::*;
use taper_core::dsp::Dither;
use taper_core::effects::{self, EqBand, EqKind, FadeCurve, Mixer, Normalize, ProcessOptions, Track};
use taper_core::plugins::{self as plug, Plugin, PluginInfo, PluginSlot};
use taper_core::polywav;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NormKind {
    Off,
    Lufs,
    Peak,
    TruePeak,
}

pub(crate) struct ProcessState {
    fade_in_on: bool,
    fade_in: f64,
    fade_out_on: bool,
    fade_out: f64,
    curve: FadeCurve,
    eq: Vec<EqBand>,
    norm: NormKind,
    lufs: f64,
    peak: f64,
    per_track: bool,
    ceiling_on: bool,
    ceiling: f64,
    pub(crate) gain: f64,
    bits: String,
    rate: String,
    dither: Dither,
    channels: String,
    use_convert_format: bool,
    pub(crate) mixer_on: bool,
    pub(crate) combine: bool,
    pub(crate) mono: bool,
    pub(crate) tracks: Vec<Track>,
    pub(crate) labels: Vec<String>,
    width_on: bool,
    width: f64,
    pub plugins: Vec<PluginSlot>,
    /// A live instance per slot, for parameter names and value text.
    live: Vec<Option<Box<dyn Plugin>>>,
    /// The master chain is on (each plugin has its own bypass too).
    pub(crate) master_fx_on: bool,
    /// Live instances for each track's plugins, like `live`.
    track_live: Vec<Vec<Option<Box<dyn Plugin>>>>,
    /// The FX chain window, when it's open.
    pub(crate) fx_open: Option<FxTarget>,
    /// Plugins' own windows that are showing.
    windows: Vec<PluginWindow>,
    pub available: Vec<PluginInfo>,
    pub scanned: bool,
    pick: usize,
    plugin_error: String,
}

impl Default for ProcessState {
    fn default() -> Self {
        ProcessState {
            fade_in_on: false,
            fade_in: 3.0,
            fade_out_on: false,
            fade_out: 8.0,
            curve: FadeCurve::Sine,
            eq: Vec::new(),
            norm: NormKind::Off,
            lufs: -16.0,
            peak: -1.0,
            per_track: false,
            ceiling_on: true,
            ceiling: -1.0,
            gain: 0.0,
            bits: "same".into(),
            rate: String::new(),
            dither: Dither::Tpdf,
            channels: String::new(),
            use_convert_format: false,
            mixer_on: false,
            combine: false,
            mono: false,
            tracks: Vec::new(),
            labels: Vec::new(),
            width_on: false,
            width: 1.0,
            plugins: Vec::new(),
            live: Vec::new(),
            master_fx_on: true,
            track_live: Vec::new(),
            windows: Vec::new(),
            fx_open: None,
            available: Vec::new(),
            scanned: false,
            pick: 0,
            plugin_error: String::new(),
        }
    }
}

/// Whose plugin chain the FX window shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FxTarget {
    Master,
    /// Index into the mixer's tracks.
    Track(usize),
}

/// Make tracks for every channel of `sources`, where each channel sits.
pub(crate) fn make_tracks(p: &mut ProcessState, sources: &[PathBuf]) {
    match effects::track_labels(sources) {
        Ok(labels) => {
            let n = labels.len();
            p.tracks = (0..n).map(|c| Track { pan: Some(Mixer::default_pan(c, n)), ..Track::new(c) }).collect();
            p.labels = labels;
        }
        Err(e) => p.labels = vec![format!("error: {e}")],
    }
    p.track_live.clear();
    if matches!(p.fx_open, Some(FxTarget::Track(_))) {
        p.fx_open = None;
    }
}

pub(crate) struct PolyChannel {
    pub name: String,
    pub peak_db: f64,
    pub rms_db: f64,
    pub selected: bool,
}

#[derive(Default)]
pub(crate) struct PolyState {
    pub file: Option<PathBuf>,
    pub format: String,
    pub channels: Vec<PolyChannel>,
    /// One file with all checked channels (true) or one mono file per channel.
    pub together: bool,
    candidates: Vec<PathBuf>,
    seen: Vec<PathBuf>,
}

fn db(v: f64) -> String {
    if v.is_finite() {
        format!("{v:.1}")
    } else {
        "-inf".into()
    }
}

impl App {
    pub(crate) fn process_options(&self) -> Result<ProcessOptions, String> {
        let p = &self.process;
        let channels = match p.channels.trim() {
            "" => None,
            c => Some(polywav::parse_channel_list(c)?),
        };
        let sample = match p.bits.as_str() {
            "same" => None,
            b => Some(b.parse::<ops::SampleFormat>()?),
        };
        let rate = match p.rate.trim() {
            "" => None,
            r => Some(r.parse::<u32>().map_err(|_| format!("bad sample rate {r:?}"))?),
        };
        if p.mixer_on && p.tracks.is_empty() {
            return Err("press \"Make tracks\" to set up the mixer".into());
        }
        Ok(ProcessOptions {
            channels,
            mixer: (p.mixer_on || p.combine)
                .then(|| Mixer { tracks: if p.mixer_on { p.tracks.clone() } else { Vec::new() }, mono: p.mono }),
            recenter: self.editor.recenter_settings(),
            width: p.width_on.then_some(p.width),
            rate,
            sample,
            fade_in: if p.fade_in_on { p.fade_in } else { 0.0 },
            fade_out: if p.fade_out_on { p.fade_out } else { 0.0 },
            fade_curve: p.curve,
            eq: p.eq.clone(),
            plugins: if p.master_fx_on { p.plugins.clone() } else { Vec::new() },
            normalize: match p.norm {
                NormKind::Off => None,
                NormKind::Lufs => Some(Normalize::Lufs(p.lufs)),
                NormKind::Peak => Some(Normalize::Peak(p.peak)),
                NormKind::TruePeak => Some(Normalize::TruePeak(p.peak)),
            },
            per_track: p.per_track,
            true_peak_ceiling: p.ceiling_on.then_some(p.ceiling),
            gain_db: p.gain,
            dither: p.dither,
        })
    }

    pub(crate) fn process_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        help::heading(ui, "Process", "tab.process");
        ui.label(
            "The selected files (or all) are one set, in list order: the fade in goes on the first file and the \
             fade out on the last. Normalization uses one gain for the whole set unless \"each file\" is on.",
        );
        let files = self.lossless_targets();
        let busy = self.busy();
        let mut scan = false;
        let mut open_fx = None;
        egui::ScrollArea::vertical().id_salt("process").show(ui, |ui| {
            let p = &mut self.process;
            ui.add_space(4.0);
            help::section(ui, "Fades", "process.fades");
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.fade_in_on, "Fade in first track over").help("process.fade_in");
                ui.add_enabled(
                    p.fade_in_on,
                    egui::DragValue::new(&mut p.fade_in).range(0.0..=120.0).speed(0.1).suffix(" s"),
                )
                .help("process.fade_in");
                ui.add_space(12.0);
                ui.checkbox(&mut p.fade_out_on, "Fade out last track over").help("process.fade_out");
                ui.add_enabled(
                    p.fade_out_on,
                    egui::DragValue::new(&mut p.fade_out).range(0.0..=120.0).speed(0.1).suffix(" s"),
                )
                .help("process.fade_out");
                ui.add_space(12.0);
                egui::ComboBox::from_label("curve")
                    .selected_text(p.curve.name())
                    .show_ui(ui, |ui| {
                        for c in FadeCurve::ALL {
                            ui.selectable_value(&mut p.curve, c, c.name());
                        }
                    })
                    .response
                    .help("process.curve");
            });

            ui.separator();
            help::section(ui, "Tracks", "process.tracks");
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.mixer_on, "Split channels into tracks").help("process.mixer");
                ui.checkbox(&mut p.combine, "Combine the files into one").help("process.combine");
                ui.checkbox(&mut p.mono, "mono output").help("process.mono");
            });
            if p.mixer_on {
                let sources: Vec<PathBuf> =
                    if p.combine { files.clone() } else { files.iter().take(1).cloned().collect() };
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!sources.is_empty(), egui::Button::new("Make tracks"))
                        .help("process.make_tracks")
                        .clicked()
                    {
                        make_tracks(p, &sources);
                    }
                    ui.label(if p.combine {
                        "from the channels of all selected files"
                    } else {
                        "from the first file's channels; the same settings apply to every file in the set"
                    });
                });
                egui::Grid::new("tracks").striped(true).show(ui, |ui| {
                    for (i, t) in p.tracks.iter_mut().enumerate() {
                        let label = p.labels.get(i).cloned().unwrap_or_else(|| format!("ch {}", t.channel + 1));
                        ui.label(format!("{}  {label}", t.channel + 1));
                        ui.toggle_value(&mut t.mute, "M").help("process.mute");
                        ui.toggle_value(&mut t.solo, "S").help("process.solo");
                        ui.toggle_value(&mut t.invert, "Ø").help("process.invert");
                        ui.add(egui::DragValue::new(&mut t.gain_db).range(-60.0..=24.0).speed(0.1).suffix(" dB"))
                            .help("process.gain");
                        let mut pan = t.pan.unwrap_or(0.0);
                        let text = match pan {
                            x if x.abs() < 0.005 => "C".to_string(),
                            x if x < 0.0 => format!("L{:.0}", -x * 100.0),
                            x => format!("R{:.0}", x * 100.0),
                        };
                        if ui
                            .add(egui::Slider::new(&mut pan, -1.0..=1.0).show_value(false).text(text))
                            .help("process.pan")
                            .changed()
                        {
                            t.pan = Some(pan);
                        }
                        let fx = format!("FX ({})", t.plugins.len());
                        if ui
                            .add(egui::Button::new(fx).selected(p.fx_open == Some(FxTarget::Track(i))))
                            .help("mixer.fx")
                            .clicked()
                        {
                            open_fx = Some(FxTarget::Track(i));
                        }
                        ui.collapsing(format!("EQ ({})", t.eq.len()), |ui| {
                            eq_editor(ui, &format!("t{i}"), &mut t.eq);
                            if !t.eq.is_empty() {
                                eq_curve(ui, &t.eq);
                            }
                        })
                        .header_response
                        .help("process.track_eq");
                        ui.end_row();
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.width_on, "Stereo width").help("process.width");
                ui.add_enabled(p.width_on, egui::Slider::new(&mut p.width, 0.0..=3.0).fixed_decimals(2))
                    .help("process.width");
                ui.label("0 = mono, 1 = as recorded, above 1 = wider");
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.editor.recenter_on, "Recenter stereo").help("process.recenter");
                ui.weak("set up on the Editor tab, where you can hear it");
            });

            ui.separator();
            help::section(ui, "EQ (all channels)", "process.eq");
            eq_editor(ui, "master", &mut p.eq);
            if !p.eq.is_empty() {
                eq_curve(ui, &p.eq);
            }

            ui.separator();
            help::section(ui, "Plugins (VST3)", "process.plugins");
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.master_fx_on, "Master chain on").help("mixer.fx_chain_on");
                if ui.button("Open in a window").help("mixer.fx").clicked() {
                    open_fx = Some(FxTarget::Master);
                }
            });
            scan |= chain_ui(
                ui,
                "master",
                "master",
                &mut p.windows,
                &mut p.plugins,
                &mut p.live,
                &p.available,
                &mut p.pick,
                &mut p.plugin_error,
                p.scanned,
                busy,
            );
            ui.label(
                "The master chain runs after the EQ, on every file. Each track can have its own chain too (its FX button). On a Mac, each plugin opens in its own window; the sliders work everywhere.",
            );

            ui.separator();
            help::section(ui, "Level", "process.level");
            ui.horizontal(|ui| {
                ui.label("Normalize to").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::Off, "off").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::Lufs, "loudness").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::Peak, "sample peak").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::TruePeak, "true peak").help("process.normalize");
                match p.norm {
                    NormKind::Lufs => {
                        ui.add(egui::DragValue::new(&mut p.lufs).range(-40.0..=0.0).speed(0.1).suffix(" LUFS"))
                            .help("process.normalize");
                    }
                    NormKind::Peak | NormKind::TruePeak => {
                        ui.add(egui::DragValue::new(&mut p.peak).range(-20.0..=0.0).speed(0.1).suffix(" dB"))
                            .help("process.normalize");
                    }
                    NormKind::Off => {}
                }
                ui.checkbox(&mut p.per_track, "each file on its own").help("process.per_track");
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.ceiling_on, "True-peak ceiling").help("process.ceiling");
                ui.add_enabled(
                    p.ceiling_on,
                    egui::DragValue::new(&mut p.ceiling).range(-20.0..=0.0).speed(0.1).suffix(" dBTP"),
                )
                .help("process.ceiling");
                ui.add_space(12.0);
                ui.label("Extra gain").help("process.extra_gain");
                ui.add(egui::DragValue::new(&mut p.gain).range(-40.0..=40.0).speed(0.1).suffix(" dB"))
                    .help("process.extra_gain");
            });
            ui.label("Common targets: -14 LUFS streaming, -16 LUFS portable/podcast, -23 LUFS broadcast (EBU R128).");

            ui.separator();
            help::section(ui, "Output", "process.output");
            ui.horizontal(|ui| {
                ui.label("Bit depth").help("process.bits");
                egui::ComboBox::from_id_salt("pbits")
                    .selected_text(p.bits.clone())
                    .show_ui(ui, |ui| {
                        for b in ["same", "16", "24", "32", "32f"] {
                            ui.selectable_value(&mut p.bits, b.to_string(), b);
                        }
                    })
                    .response
                    .help("process.bits");
                ui.label("Dither").help("process.dither");
                egui::ComboBox::from_id_salt("dither")
                    .selected_text(p.dither.name())
                    .show_ui(ui, |ui| {
                        for d in Dither::ALL {
                            ui.selectable_value(&mut p.dither, d, d.name());
                        }
                    })
                    .response
                    .help("process.dither");
                ui.label("Sample rate").help("process.rate");
                rate_combo(ui, "process-rate", &mut p.rate, true).help("process.rate");
                ui.label("Channels").help("process.channels");
                ui.add(egui::TextEdit::singleline(&mut p.channels).hint_text("all, or e.g. 7,8").desired_width(110.0))
                    .help("process.channels");
            });
            ui.checkbox(
                &mut p.use_convert_format,
                "Write in the Convert tab's format and folder (otherwise each file's own format)",
            )
            .help("process.use_convert_format");
            ui.label(
                "Dither applies when going to 16 or 24 bits. \"shaped\" pushes the noise above 15 kHz (44.1/48 kHz).",
            );
        });

        if let Some(t) = open_fx {
            self.process.fx_open = Some(t);
        }
        if scan {
            self.scan_plugins(ctx);
        }
        ui.separator();
        let opts = self.process_options();
        if let Err(e) = &opts {
            ui.colored_label(egui::Color32::LIGHT_RED, e);
        }
        ui.horizontal(|ui| {
            let ready = !busy && !files.is_empty() && opts.is_ok();
            if ui.add_enabled(ready, egui::Button::new("Measure levels")).help("process.measure").clicked() {
                let files = files.clone();
                let ch = opts.as_ref().ok().and_then(|o| o.channels.clone());
                self.start(ctx, "Levels", move |r| match effects::measure(&files, ch.as_deref()) {
                    Ok(m) => {
                        r.line(format!("{:>8} {:>8} {:>8}  file", "LUFS", "peak", "TP"));
                        for (f, l, p, t) in &m.files {
                            r.line(format!(
                                "{:>8} {:>8} {:>8}  {}",
                                l.map_or("-".into(), db),
                                db(*p),
                                db(*t),
                                f.display()
                            ));
                        }
                        r.line(format!(
                            "{:>8} {:>8} {:>8}  (all)",
                            m.album_lufs.map_or("-".into(), db),
                            db(m.album_peak),
                            db(m.album_true_peak)
                        ));
                        true
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                });
            }
            let noop = opts.as_ref().map_or(true, |o| o.is_noop());
            if ui.add_enabled(ready && !noop, egui::Button::new("Process")).help("process.run").clicked() {
                let opts = opts.clone().unwrap();
                let files = files.clone();
                let convert_spec = self.spec();
                let like_input = self.spec_like_input();
                let use_convert = self.process.use_convert_format;
                let combine = self.process.combine;
                self.start(ctx, "Process", move |r| {
                    let total = if combine { 1 } else { files.len() }
                        * if opts.normalize.is_some() || opts.true_peak_ceiling.is_some() { 2 } else { 1 };
                    let mut step = 0;
                    let items: Vec<Vec<PathBuf>> =
                        if combine { vec![files.clone()] } else { files.iter().map(|f| vec![f.clone()]).collect() };
                    let suffix = if combine { "-mix" } else { "-processed" };
                    let res = effects::process_items(
                        &items,
                        &opts,
                        |f| Ok(if use_convert { convert_spec.clone() } else { like_input(f) }),
                        |f, spec| spec.path_for(f, suffix),
                        |msg| {
                            if r.cancelled() {
                                return Err(taper_core::Error::msg("stopped"));
                            }
                            r.progress(step, total);
                            step += 1;
                            r.line(msg.to_string());
                            Ok(())
                        },
                    );
                    match res {
                        Ok(results) => {
                            for x in results {
                                let mut notes = vec![format!("gain {:+.2} dB", x.gain_db)];
                                if let Some(l) = x.lufs_after() {
                                    notes.push(format!("{l:.1} LUFS"));
                                }
                                if let Some(t) = x.true_peak_after() {
                                    notes.push(format!("{} dBTP", db(t)));
                                }
                                if x.faded_in {
                                    notes.push("faded in".into());
                                }
                                if x.faded_out {
                                    notes.push("faded out".into());
                                }
                                let ext = x.output.extension().and_then(|e| e.to_str()).unwrap_or("");
                                if !matches!(ext, "wav" | "aif" | "aiff") {
                                    let _ = tags::copy(&x.input, &x.output);
                                }
                                r.line(format!(
                                    "OK      {} -> {}  {}",
                                    x.input.display(),
                                    x.output.display(),
                                    notes.join(", ")
                                ));
                            }
                            r.progress(total, total);
                            true
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
            ui.label(format!("{} file(s); outputs get \"-processed\" added to the name", files.len()));
        });
    }

    pub(crate) fn polywav_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        help::heading(ui, "Polywav ISO tracks", "tab.polywav");
        ui.label(
            "Multitrack recorders (Sound Devices, Zoom, Tascam…) write one WAV holding every input. Pick the \
             channels you want and export them as ISO files, or use them in the Process tab's Channels box.",
        );
        let busy = self.busy();
        // Opening files every frame would be slow: refresh the list when the file list changes.
        let key: Vec<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
        if key != self.poly.seen {
            self.poly.candidates = key
                .iter()
                .filter(|p| {
                    matches!(audio::detect(p), Ok(audio::AudioKind::Wav))
                        && audio::open(p).is_ok_and(|r| r.format().channels > 2)
                })
                .cloned()
                .collect();
            self.poly.seen = key;
            if !self.poly.file.as_ref().is_some_and(|f| self.poly.candidates.contains(f)) {
                self.poly.file = self.poly.candidates.first().cloned();
                self.poly.channels.clear();
            }
        }
        let wavs = self.poly.candidates.clone();
        ui.horizontal(|ui| {
            let label = self.poly.file.as_ref().map_or("choose a file".to_string(), |f| f.display().to_string());
            egui::ComboBox::from_label("file")
                .selected_text(label)
                .width(420.0)
                .show_ui(ui, |ui| {
                    for w in &wavs {
                        if ui.selectable_label(self.poly.file.as_ref() == Some(w), w.display().to_string()).clicked() {
                            self.poly.file = Some(w.clone());
                            self.poly.channels.clear();
                        }
                    }
                })
                .response
                .help("polywav.file");
            if wavs.is_empty() {
                ui.label("(add WAV files with more than two channels in the Files tab)");
            }
        });
        let Some(file) = self.poly.file.clone() else { return };
        if self.poly.channels.is_empty() {
            if ui.add_enabled(!busy, egui::Button::new("Read channels and levels")).help("polywav.read").clicked() {
                let f = file.clone();
                self.start(ctx, "Polywav channels", move |r| {
                    let fmt = match audio::open(&f) {
                        Ok(a) => a.format(),
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            return false;
                        }
                    };
                    let names = polywav::track_names(&f).unwrap_or_default();
                    match polywav::channel_levels(&f) {
                        Ok(levels) => {
                            let rows = levels
                                .iter()
                                .enumerate()
                                .map(|(c, l)| PolyChannel {
                                    name: names
                                        .iter()
                                        .find(|(i, _)| *i == c)
                                        .map(|(_, n)| n.clone())
                                        .unwrap_or_default(),
                                    peak_db: l.peak_db,
                                    rms_db: l.rms_db,
                                    selected: false,
                                })
                                .collect();
                            r.send(Msg::Poly(f.clone(), fmt.to_string(), rows));
                            r.line(format!("OK      {}: {} channels", f.display(), fmt.channels));
                            true
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
            return;
        }
        ui.label(&self.poly.format);
        egui::Grid::new("poly").striped(true).show(ui, |ui| {
            ui.strong("");
            ui.strong("Ch");
            ui.strong("Track name");
            ui.strong("Peak dBFS").help("polywav.peak");
            ui.strong("RMS dBFS").help("polywav.rms");
            ui.end_row();
            for (i, c) in self.poly.channels.iter_mut().enumerate() {
                ui.checkbox(&mut c.selected, "").help("polywav.select");
                ui.label((i + 1).to_string());
                ui.label(if c.name.is_empty() { "—" } else { &c.name });
                ui.label(db(c.peak_db));
                ui.label(db(c.rms_db));
                ui.end_row();
            }
        });
        let chosen: Vec<usize> =
            self.poly.channels.iter().enumerate().filter(|(_, c)| c.selected).map(|(i, _)| i).collect();
        ui.horizontal(|ui| {
            if ui.button("All").help("polywav.select").clicked() {
                self.poly.channels.iter_mut().for_each(|c| c.selected = true);
            }
            if ui.button("None").help("polywav.select").clicked() {
                self.poly.channels.iter_mut().for_each(|c| c.selected = false);
            }
            ui.radio_value(&mut self.poly.together, false, "one mono file per channel").help("polywav.mono");
            ui.radio_value(&mut self.poly.together, true, "one file with these channels (e.g. a stereo pair)")
                .help("polywav.together");
        });
        ui.horizontal(|ui| {
            let list = chosen.iter().map(|c| (c + 1).to_string()).collect::<Vec<_>>().join(",");
            if ui
                .add_enabled(!busy && !chosen.is_empty(), egui::Button::new("Export ISO tracks"))
                .help("polywav.export")
                .clicked()
            {
                let groups: Vec<Vec<usize>> =
                    if self.poly.together { vec![chosen.clone()] } else { chosen.iter().map(|&c| vec![c]).collect() };
                let spec = self.spec();
                let f = file.clone();
                self.start(ctx, "Export ISO tracks", move |r| match polywav::split(&f, &groups, &spec) {
                    Ok(made) => {
                        for m in made {
                            r.line(format!("OK      -> {}", m.display()));
                        }
                        true
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                });
            }
            if ui
                .add_enabled(!chosen.is_empty(), egui::Button::new("Use in Process tab"))
                .help("polywav.use_in_process")
                .clicked()
            {
                self.process.channels = list.clone();
                self.tab = Tab::Process;
            }
            ui.label(
                "Exports use the Convert tab's format and folder; 32-bit float stays float in WAV, AIFF and WavPack.",
            );
        });
    }
}

/// Rows of EQ bands with add/remove buttons.
/// A plugin chain: add, reorder, bypass and remove plugins, and set their
/// parameters. Returns true when the person asked to look for plugins.
#[allow(clippy::too_many_arguments)]
fn chain_ui(
    ui: &mut egui::Ui,
    id: &str,
    place: &str,
    windows: &mut Vec<PluginWindow>,
    slots: &mut Vec<PluginSlot>,
    live: &mut Vec<Option<Box<dyn Plugin>>>,
    available: &[PluginInfo],
    pick: &mut usize,
    error: &mut String,
    scanned: bool,
    busy: bool,
) -> bool {
    let mut scan = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!busy, egui::Button::new(if scanned { "Rescan" } else { "Find plugins" }))
            .help("process.find_plugins")
            .clicked()
        {
            scan = true;
        }
        if !available.is_empty() {
            let label = available.get(*pick).map_or(String::new(), |i| i.to_string());
            egui::ComboBox::from_id_salt(("plugpick", id))
                .selected_text(label)
                .width(300.0)
                .show_ui(ui, |ui| {
                    for (i, info) in available.iter().enumerate() {
                        ui.selectable_value(pick, i, info.to_string());
                    }
                })
                .response
                .help("process.plugin_pick");
            if ui.button("Add").help("process.plugin_add").clicked() {
                if let Some(info) = available.get(*pick).cloned() {
                    match plug::load(&info) {
                        Ok(inst) => {
                            // Show its own window straight away, as recording programs do.
                            if inst.ui().is_some() {
                                let _ = open_window(place, slots.len(), &info, inst.as_ref(), windows);
                            }
                            slots.push(PluginSlot::new(info));
                            live.resize_with(slots.len() - 1, || None);
                            live.push(Some(inst));
                            error.clear();
                        }
                        Err(e) => *error = e.to_string(),
                    }
                }
            }
        } else if scanned {
            ui.label("No VST3 effect plugins found in the standard folders.");
        } else {
            ui.weak("Find plugins first: it looks in the standard VST3 folders.");
        }
    });
    if !error.is_empty() {
        ui.colored_label(egui::Color32::LIGHT_RED, error.as_str());
    }
    if slots.is_empty() {
        ui.weak("No plugins in this chain yet.");
    }
    live.resize_with(slots.len(), || None);
    let mut remove = None;
    let mut swap = None;
    let n = slots.len();
    for (i, (slot, live)) in slots.iter_mut().zip(live.iter_mut()).enumerate() {
        ui.horizontal(|ui| {
            let mut on = !slot.bypass;
            if ui.checkbox(&mut on, "").help("process.plugin_bypass").changed() {
                slot.bypass = !on;
            }
            let name = egui::RichText::new(format!("{}. {}", i + 1, slot.plugin.name));
            ui.label(if slot.bypass { name.weak().strikethrough() } else { name.strong() });
            if ui.add_enabled(i > 0, egui::Button::new("Up").small()).help("process.plugin_order").clicked() {
                swap = Some((i, i - 1));
            }
            if ui.add_enabled(i + 1 < n, egui::Button::new("Down").small()).help("process.plugin_order").clicked() {
                swap = Some((i, i + 1));
            }
            if ui.small_button("Remove").help("process.plugin_order").clicked() {
                remove = Some(i);
            }
        });
        if live.is_none() {
            *live = plug::load(&slot.plugin).ok().map(|mut l| {
                if let Some(st) = &slot.state {
                    let _ = l.load_state(st);
                }
                for &(id, v) in &slot.params {
                    l.set_param(id, v);
                }
                l
            });
        }
        let Some(inst) = live.as_mut() else {
            ui.colored_label(egui::Color32::LIGHT_RED, "couldn't load this plugin");
            continue;
        };
        if inst.ui().is_some() && ui.button("Open plugin window").help("process.plugin_window").clicked() {
            if let Err(e) = open_window(place, i, &slot.plugin, inst.as_ref(), windows) {
                *error = e.to_string();
            }
        }
        let settings = egui::CollapsingHeader::new("Settings").id_salt(("plugset", id, i)).show(ui, |ui| {
            egui::Grid::new(("plugparams", id, i)).show(ui, |ui| {
                for pi in inst.params().into_iter().filter(|p| !p.hidden && !p.read_only && !p.bypass) {
                    let mut v = inst.param(pi.id);
                    ui.label(&pi.name);
                    let text = inst.param_text(pi.id, v);
                    let slider = egui::Slider::new(&mut v, 0.0..=1.0).show_value(false).text(text);
                    let slider = if pi.steps > 0 { slider.step_by(1.0 / pi.steps as f64) } else { slider };
                    if ui.add(slider).changed() {
                        inst.set_param(pi.id, v);
                        slot.params.retain(|(id, _)| *id != pi.id);
                        slot.params.push((pi.id, v));
                    }
                    if ui.small_button("reset").clicked() {
                        inst.set_param(pi.id, pi.default);
                        slot.params.retain(|(id, _)| *id != pi.id);
                        slot.params.push((pi.id, pi.default));
                    }
                    ui.end_row();
                }
            });
        });
        settings.header_response.help("process.plugin_settings");
    }
    if remove.is_some() || swap.is_some() {
        // Positions change: close this chain's plugin windows.
        windows.retain(|w| {
            if w.place != place {
                return true;
            }
            if let Some(u) = w.ui.upgrade() {
                u.close();
            }
            false
        });
    }
    if let Some(i) = remove {
        slots.remove(i);
        live.remove(i);
    }
    if let Some((a, b)) = swap {
        slots.swap(a, b);
        live.swap(a, b);
    }
    scan
}

/// A plugin's own window that is showing, and which slot it belongs to.
pub(crate) struct PluginWindow {
    /// "master" or "track N", as the live chains name them.
    place: String,
    index: usize,
    plugin: String,
    /// On the instance that plays (its meters move), not the GUI's copy.
    playing: bool,
    ui: std::sync::Weak<dyn plug::PluginUi>,
}

/// Where a chain's plugins run in live playback.
fn place_of(target: FxTarget, tracks: &[Track]) -> String {
    match target {
        FxTarget::Master => "master".into(),
        FxTarget::Track(i) => tracks.get(i).map_or(String::new(), |t| format!("track {}", t.channel)),
    }
}

/// Show slot `index`'s own window: on the instance playing in the Editor
/// when there is one, so its meters and displays follow the sound,
/// otherwise on the GUI's copy (moved over once playback has it).
fn open_window(
    place: &str,
    index: usize,
    plugin: &PluginInfo,
    copy: &dyn Plugin,
    windows: &mut Vec<PluginWindow>,
) -> taper_core::error::Result<()> {
    let live = plug::live_ui(place, index, plugin);
    let playing = live.is_some();
    let ui = live.or_else(|| copy.ui()).ok_or_else(|| taper_core::error::Error::msg("no window of its own"))?;
    ui.open()?;
    windows.retain(|w| !(w.place == place && w.index == index));
    windows.push(PluginWindow {
        place: place.to_string(),
        index,
        plugin: plugin.id.clone(),
        playing,
        ui: std::sync::Arc::downgrade(&ui),
    });
    Ok(())
}

impl App {
    pub(crate) fn scan_plugins(&mut self, ctx: &egui::Context) {
        self.start(ctx, "Find plugins", |r| {
            let (list, failed) = plug::scan(&[]);
            for (p, e) in &failed {
                r.line(format!("skipped {}: {e}", p.display()));
            }
            r.line(format!("found {} plugins", list.len()));
            r.send(Msg::Plugins(list));
            true
        });
    }

    /// The FX window: one track's plugin chain, or the master's.
    /// Carry changes made in plugins' own windows into their slots: each
    /// parameter as it changes (heard live), and the plugin's whole state
    /// once its window is closed. Call every frame.
    pub(crate) fn sync_plugin_windows(&mut self) {
        let p = &mut self.process;
        let mut windows = std::mem::take(&mut p.windows);
        windows.retain_mut(|w| {
            let slot = if w.place == "master" {
                p.plugins.get_mut(w.index)
            } else {
                p.tracks
                    .iter_mut()
                    .find(|t| format!("track {}", t.channel) == w.place)
                    .and_then(|t| t.plugins.get_mut(w.index))
            };
            let (Some(slot), Some(ui)) = (slot, w.ui.upgrade()) else { return false };
            if slot.plugin.id != w.plugin {
                ui.close();
                return false;
            }
            let Some(open) = ui.poll() else { return false };
            for (id, v) in ui.take_edits() {
                slot.params.retain(|(i, _)| *i != id);
                slot.params.push((id, v));
            }
            if !open {
                // Settings that aren't parameters (curves, modes...) too.
                if let Ok(st) = ui.save_state() {
                    slot.state = Some(st);
                    slot.params.clear();
                }
                return false;
            }
            if !w.playing {
                // Playback has picked the plugin up: move the window to the
                // instance that plays, so its meters follow the sound.
                if let Some(live) = plug::live_ui(&w.place, w.index, &slot.plugin) {
                    if live.open().is_ok() {
                        ui.close();
                        w.ui = std::sync::Arc::downgrade(&live);
                        w.playing = true;
                    }
                }
            }
            true
        });
        p.windows = windows;
    }

    pub(crate) fn fx_window(&mut self, ctx: &egui::Context) {
        let Some(target) = self.process.fx_open else { return };
        let busy = self.busy();
        let p = &mut self.process;
        let title = match target {
            FxTarget::Master => "FX: Master".to_string(),
            FxTarget::Track(i) => match p.tracks.get(i) {
                Some(t) => {
                    let label = p.labels.get(i).cloned().unwrap_or_default();
                    format!("FX: Track {} {label}", t.channel + 1)
                }
                None => {
                    p.fx_open = None;
                    return;
                }
            },
        };
        p.track_live.resize_with(p.tracks.len(), Vec::new);
        let mut open = true;
        let mut scan = false;
        // A window of its own, which can be moved anywhere (even outside
        // TaperTools' window).
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([560.0, 420.0])
            .with_min_inner_size([480.0, 240.0]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("fx-window"), builder, |ui, _class| {
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                open = false;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                let place = place_of(target, &p.tracks);
                let ProcessState {
                    tracks,
                    plugins,
                    live,
                    track_live,
                    available,
                    pick,
                    plugin_error,
                    scanned,
                    windows,
                    ..
                } = p;
                let (slots, live, on): (&mut Vec<PluginSlot>, _, bool) = match target {
                    FxTarget::Master => (plugins, live, p.master_fx_on),
                    FxTarget::Track(i) => {
                        let on = !tracks[i].fx_bypass;
                        (&mut tracks[i].plugins, &mut track_live[i], on)
                    }
                };
                let mut on_now = on;
                ui.horizontal(|ui| {
                    ui.checkbox(&mut on_now, "Chain on").help("mixer.fx_chain_on");
                    let active = slots.iter().filter(|s| !s.bypass).count();
                    ui.weak(format!("{} plugin{}, {active} on", slots.len(), if slots.len() == 1 { "" } else { "s" }));
                });
                ui.separator();
                egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    ui.add_enabled_ui(true, |ui| {
                        scan = chain_ui(
                            ui,
                            &format!("{target:?}"),
                            &place,
                            windows,
                            slots,
                            live,
                            available,
                            pick,
                            plugin_error,
                            *scanned,
                            busy,
                        );
                    });
                });
                ui.separator();
                ui.weak(
                    "You hear the plugins as the Editor plays (with \"Hear Process tab settings\" on), and \
                     they're applied when you process or split files. Adding a plugin may cause a short gap \
                     in the sound; changing settings or switching plugins on and off doesn't.",
                );
                if on_now != on {
                    match target {
                        FxTarget::Master => p.master_fx_on = on_now,
                        FxTarget::Track(i) => {
                            p.tracks[i].fx_bypass = !on_now;
                            p.mixer_on = true;
                        }
                    }
                }
                if matches!(target, FxTarget::Track(_)) && !p.tracks.is_empty() {
                    // Track plugins only run through the mixer.
                    if p.tracks.iter().any(|t| !t.plugins.is_empty()) {
                        p.mixer_on = true;
                    }
                }
            });
        });
        if !open {
            self.process.fx_open = None;
        }
        if scan {
            self.scan_plugins(ctx);
        }
    }
}

fn eq_editor(ui: &mut egui::Ui, id: &str, eq: &mut Vec<EqBand>) {
    let mut remove = None;
    for (i, b) in eq.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt((id, "eqk", i))
                .selected_text(b.kind.name())
                .show_ui(ui, |ui| {
                    for k in EqKind::ALL {
                        if ui.selectable_value(&mut b.kind, k, k.name()).changed() {
                            b.q = k.default_q();
                        }
                    }
                })
                .response
                .help("eq.kind");
            let speed = b.freq * 0.01;
            ui.add(egui::DragValue::new(&mut b.freq).range(10.0..=40_000.0).speed(speed).suffix(" Hz")).help("eq.freq");
            if b.kind.has_gain() {
                ui.add(egui::DragValue::new(&mut b.gain_db).range(-24.0..=24.0).speed(0.1).suffix(" dB"))
                    .help("eq.gain");
            }
            ui.label("Q").help("eq.q");
            ui.add(egui::DragValue::new(&mut b.q).range(0.1..=20.0).speed(0.01)).help("eq.q");
            if ui.small_button("Remove").help("eq.remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        eq.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button("+ band").help("eq.add_band").clicked() {
            eq.push(EqBand::new(EqKind::Peak, 1000.0, 0.0));
        }
        if ui.button("+ rumble filter (high-pass 40 Hz)").help("eq.rumble").clicked() {
            eq.push(EqBand::new(EqKind::HighPass, 40.0, 0.0));
        }
    });
}

/// Draw the combined EQ response, 20 Hz to 20 kHz, ±18 dB.
fn eq_curve(ui: &mut egui::Ui, bands: &[EqBand]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(640.0), 120.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let vis = ui.visuals();
    painter.rect_filled(rect, 4.0, vis.extreme_bg_color);
    let stroke_grid = egui::Stroke::new(0.5, vis.weak_text_color());
    let (lo, hi) = (20f64.log10(), 20_000f64.log10());
    let x_of = |f: f64| rect.left() + ((f.log10() - lo) / (hi - lo)) as f32 * rect.width();
    let y_of = |d: f64| rect.center().y - (d.clamp(-18.0, 18.0) / 18.0) as f32 * (rect.height() / 2.0 - 4.0);
    for f in [100.0, 1000.0, 10_000.0] {
        painter.line_segment([egui::pos2(x_of(f), rect.top()), egui::pos2(x_of(f), rect.bottom())], stroke_grid);
        painter.text(
            egui::pos2(x_of(f) + 2.0, rect.bottom() - 2.0),
            egui::Align2::LEFT_BOTTOM,
            if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") },
            egui::FontId::proportional(10.0),
            vis.weak_text_color(),
        );
    }
    painter.line_segment([egui::pos2(rect.left(), y_of(0.0)), egui::pos2(rect.right(), y_of(0.0))], stroke_grid);
    let rate = 96_000;
    let pts: Vec<egui::Pos2> = (0..=200)
        .map(|i| {
            let f = 10f64.powf(lo + (hi - lo) * i as f64 / 200.0);
            let d: f64 = bands.iter().map(|b| b.response_db(rate, f)).sum();
            egui::pos2(x_of(f), y_of(d))
        })
        .collect();
    painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, vis.selection.bg_fill)));
}

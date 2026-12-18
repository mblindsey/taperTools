//! The Editor's processing (fades, the mixer's tracks, EQ, plugins,
//! stereo width and level) and the Files tab's polywav panel (picking a
//! multitrack recorder file's channels, and ISO tracks from it).
//!
//! Processing never changes a file: Render applies it to new files.

use super::*;
use taper_core::effects::{self, EqBand, EqKind, FadeCurve, FxGroup, ProcessOptions, Track};
use taper_core::plugins::{self as plug, Plugin, PluginInfo, PluginSlot};
use taper_core::polywav;

pub(crate) use taper_core::project::NormKind;
use taper_core::project::{Processing as SavedProcessing, RecenterSettings};

pub(crate) struct ProcessState {
    pub(crate) fade_in_on: bool,
    pub(crate) fade_in: f64,
    pub(crate) fade_out_on: bool,
    pub(crate) fade_out: f64,
    pub(crate) curve: FadeCurve,
    pub(crate) eq: Vec<EqBand>,
    pub(crate) norm: NormKind,
    pub(crate) lufs: f64,
    pub(crate) peak: f64,
    pub(crate) per_track: bool,
    pub(crate) ceiling_on: bool,
    pub(crate) ceiling: f64,
    pub(crate) gain: f64,
    pub(crate) mixer_on: bool,
    pub(crate) mono: bool,
    pub(crate) tracks: Vec<Track>,
    pub(crate) labels: Vec<String>,
    /// FX groups: tracks sharing one plugin chain (see `Track::group`).
    pub(crate) groups: Vec<FxGroup>,
    /// The tracks picked in the lanes or the mixer (indexes into `tracks`),
    /// for the tracks' right-click menu.
    pub(crate) selected: std::collections::BTreeSet<usize>,
    /// The track last clicked, where a Shift-click's run starts.
    pub(crate) anchor: Option<usize>,
    pub(crate) width_on: bool,
    pub(crate) width: f64,
    pub plugins: Vec<PluginSlot>,
    /// A live instance per slot, for parameter names and value text.
    live: Vec<Option<Box<dyn Plugin>>>,
    /// The master chain is on (each plugin has its own bypass too).
    pub(crate) master_fx_on: bool,
    /// Live instances for each track's plugins, like `live`.
    track_live: Vec<Vec<Option<Box<dyn Plugin>>>>,
    /// And for each FX group's.
    group_live: Vec<Vec<Option<Box<dyn Plugin>>>>,
    /// The FX chain window, when it's open.
    pub(crate) fx_open: Option<FxTarget>,
    /// Plugins' own windows that are showing.
    pub(crate) windows: Vec<PluginWindow>,
    pub available: Vec<PluginInfo>,
    pub scanned: bool,
    pick: usize,
    plugin_error: String,
}

impl Default for ProcessState {
    fn default() -> Self {
        // The starting values are the project file's, so the two agree.
        let d = SavedProcessing::default();
        ProcessState {
            fade_in_on: d.fade_in_on,
            fade_in: d.fade_in,
            fade_out_on: d.fade_out_on,
            fade_out: d.fade_out,
            curve: d.curve,
            eq: d.eq,
            norm: d.normalize,
            lufs: d.lufs,
            peak: d.peak,
            per_track: d.per_track,
            ceiling_on: d.ceiling_on,
            ceiling: d.ceiling,
            gain: d.gain,
            mixer_on: d.mixer_on,
            mono: d.mono,
            tracks: d.tracks,
            labels: d.labels,
            groups: d.groups,
            selected: Default::default(),
            anchor: None,
            width_on: d.width_on,
            width: d.width,
            plugins: d.plugins,
            live: Vec::new(),
            master_fx_on: d.master_fx_on,
            track_live: Vec::new(),
            group_live: Vec::new(),
            windows: Vec::new(),
            fx_open: None,
            available: Vec::new(),
            scanned: false,
            pick: 0,
            plugin_error: String::new(),
        }
    }
}

impl ProcessState {
    /// Forget the GUI's copies of the tracks' plugins (tracks were joined,
    /// split or ungrouped, so the copies no longer line up).
    pub(crate) fn clear_track_live(&mut self) {
        self.track_live.clear();
    }

    /// The same for the FX groups' plugins (groups were removed).
    pub(crate) fn reset_group_live(&mut self) {
        self.group_live.clear();
    }

    /// Forget live plugin instances and windows (the chains were replaced).
    pub(crate) fn reset_live(&mut self) {
        self.live.clear();
        self.track_live.clear();
        self.group_live.clear();
        for w in self.windows.drain(..) {
            if let Some(ui) = w.ui.upgrade() {
                ui.close();
            }
        }
        self.fx_open = None;
    }
}

/// Whose plugin chain the FX window shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FxTarget {
    Master,
    /// Index into the mixer's tracks.
    Track(usize),
    /// Index into the FX groups.
    Group(usize),
}

/// Make tracks for every channel of a recording (its tracks' channels one
/// after another, only the picked ones), where each channel sits: a stereo
/// file's two channels as one stereo track, every other channel as a mono
/// track of its own.
pub(crate) fn make_tracks(p: &mut ProcessState, rec: &crate::editor::Recording) {
    let firsts: Vec<PathBuf> = rec.layout.iter().filter_map(|t| t.first().cloned()).collect();
    let made = effects::track_labels(&firsts).and_then(|all| {
        // Which file each of the recording's channels is from, and its name.
        let mut file_of = Vec::new();
        let mut stems = Vec::new();
        for (i, f) in firsts.iter().enumerate() {
            let ch = taper_core::audio::open(f)?.format().channels as usize;
            file_of.extend(std::iter::repeat_n((i, ch), ch));
            stems.push(f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        }
        let picked: Vec<usize> = rec.channels.clone().unwrap_or_else(|| (0..all.len()).collect());
        Ok(tracks_for(&picked, &all, &file_of, &stems))
    });
    match made {
        Ok((tracks, labels)) => {
            p.tracks = tracks;
            p.labels = labels;
        }
        Err(e) => p.labels = vec![format!("error: {e}")],
    }
    p.track_live.clear();
    p.selected.clear();
    // Groups no track is in any more go (the plugins with them).
    crate::tracks::drop_empty_groups(p);
    if matches!(p.fx_open, Some(FxTarget::Track(_) | FxTarget::Group(_))) {
        p.fx_open = None;
    }
}

/// The tracks (and their labels) for the `picked` channels of a recording,
/// numbered as the mixer counts them (0 for the first picked): a stereo
/// file's left and right, picked side by side, as one stereo track named
/// after the file. `labels` has a label for every channel of the
/// recording, `file_of` each channel's file and how many channels it has.
fn tracks_for(
    picked: &[usize],
    labels: &[String],
    file_of: &[(usize, usize)],
    stems: &[String],
) -> (Vec<Track>, Vec<String>) {
    let n = picked.len();
    let label = |c: usize| labels.get(c).cloned().unwrap_or_else(|| format!("ch {}", c + 1));
    let (mut tracks, mut names) = (Vec::new(), Vec::new());
    let mut k = 0;
    while k < n {
        let c = picked[k];
        let pair = file_of.get(c).filter(|(_, ch)| *ch == 2).map(|(f, _)| *f);
        let next_same = picked.get(k + 1).is_some_and(|&d| d == c + 1 && file_of.get(d).map(|x| x.0) == pair);
        if pair.is_some() && next_same {
            tracks.push(Track::stereo(k, k + 1));
            names.push(stems.get(pair.unwrap_or(0)).cloned().unwrap_or_default());
            k += 2;
        } else {
            tracks.push(Track { pan: Some(effects::Mixer::default_pan(k, n)), ..Track::new(k) });
            names.push(label(c));
            k += 1;
        }
    }
    (tracks, names)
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
    /// ISO tracks as FLAC (true) or WAV.
    pub iso_flac: bool,
    /// Where ISO tracks go; `None` is next to the file.
    pub iso_dir: Option<PathBuf>,
    candidates: Vec<PathBuf>,
    seen: Vec<PathBuf>,
    /// The Files list's details as of `seen` (see `App::meta_gen`).
    seen_gen: u64,
}

impl PolyState {
    /// ISO tracks as FLAC by default.
    pub fn with_flac() -> PolyState {
        PolyState { iso_flac: true, ..Default::default() }
    }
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
        // The same settings a project file keeps, turned into the chain the
        // same way `taper render` does.
        SavedProcessing::from(&self.process).options(&RecenterSettings::from(&self.editor))
    }

    /// The Editor's processing panel: everything that shapes the sound
    /// before Render writes it. Nothing here changes a file.
    pub(crate) fn processing_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy();
        let mut scan = false;
        let mut open_fx = None;
        let mut picks: Vec<(usize, egui::Response)> = Vec::new();
        let mut track_op = None;
        let mut measure = false;
        egui::ScrollArea::vertical().id_salt("processing").auto_shrink(false).show(ui, |ui| {
            let p = &mut self.process;
            help::section(ui, "Fades", "process.fades");
            ui.horizontal_wrapped(|ui| {
                let c = ui.checkbox(&mut p.fade_in_on, "Fade in over").help("process.fade_in");
                ui.add_enabled(
                    p.fade_in_on,
                    egui::DragValue::new(&mut p.fade_in).range(0.0..=120.0).speed(0.1).suffix(" s"),
                )
                .labelled_by(c.id)
                .help("process.fade_in");
                let c = ui.checkbox(&mut p.fade_out_on, "Fade out over").help("process.fade_out");
                ui.add_enabled(
                    p.fade_out_on,
                    egui::DragValue::new(&mut p.fade_out).range(0.0..=120.0).speed(0.1).suffix(" s"),
                )
                .labelled_by(c.id)
                .help("process.fade_out");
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
            ui.weak(
                "At the start and end of the show, after any trim; also dragged on the waveform. \
                 Heard when you render, not while playing.",
            );

            ui.separator();
            help::section(ui, "Tracks", "process.tracks");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut p.mixer_on, "Mix the tracks (gain, pan, mute, solo)").help("process.mixer");
                ui.checkbox(&mut p.mono, "mono output").help("process.mono");
            });
            if p.mixer_on {
                egui::Grid::new("tracks").striped(true).show(ui, |ui| {
                    for (i, t) in p.tracks.iter_mut().enumerate() {
                        let label = p.labels.get(i).cloned().unwrap_or_else(|| format!("ch {}", t.channel_text()));
                        let mono = if t.mono { " · mono" } else { "" };
                        let r = ui
                            .add(
                                egui::Button::selectable(
                                    p.selected.contains(&i),
                                    format!("{}  {label}{mono}", t.channel_text()),
                                )
                                .frame_when_inactive(false),
                            )
                            .help("tracks.pick");
                        picks.push((i, r));
                        ui.toggle_value(&mut t.mute, "M").help("process.mute");
                        ui.toggle_value(&mut t.solo, "S").help("process.solo");
                        ui.toggle_value(&mut t.invert, "Ø").help("process.invert");
                        ui.add(egui::DragValue::new(&mut t.gain_db).range(-60.0..=24.0).speed(0.1).suffix(" dB"))
                            .accessible_name(format!("{label} gain"))
                            .help("process.gain");
                        let mut pan = t.pan.unwrap_or(0.0);
                        let text = crate::mixer::pan_text(pan);
                        let balance = t.is_stereo() && !t.mono;
                        if ui
                            .add(egui::Slider::new(&mut pan, -1.0..=1.0).show_value(false).text(text))
                            .help(if balance { "process.balance" } else { "process.pan" })
                            .changed()
                        {
                            t.pan = Some(pan);
                        }
                        let (fx, target, help) = match t.group.filter(|&g| g < p.groups.len()) {
                            Some(g) => {
                                let n = p.groups[g].plugins.len();
                                (format!("FX ({}: {n})", p.groups[g].name), FxTarget::Group(g), "mixer.fx_group")
                            }
                            None => (format!("FX ({})", t.plugins.len()), FxTarget::Track(i), "mixer.fx"),
                        };
                        if ui.add(egui::Button::new(fx).selected(p.fx_open == Some(target))).help(help).clicked() {
                            open_fx = Some(target);
                        }
                        ui.end_row();
                        ui.label("");
                        // Each track's EQ header has the same text, so its
                        // id comes from the track.
                        ui.push_id(("track-eq", i), |ui| {
                            ui.collapsing(format!("EQ ({})", t.eq.len()), |ui| {
                                eq_editor(ui, &format!("t{i}"), &mut t.eq);
                                if !t.eq.is_empty() {
                                    eq_curve(ui, &t.eq);
                                }
                            })
                            .header_response
                            .help("process.track_eq");
                        });
                        ui.end_row();
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                let c = ui.checkbox(&mut p.width_on, "Stereo width").help("process.width");
                ui.add_enabled(p.width_on, egui::Slider::new(&mut p.width, 0.0..=3.0).fixed_decimals(2))
                    .labelled_by(c.id)
                    .help("process.width");
            });
            ui.weak("0 = mono, 1 = as recorded, above 1 = wider. Recentering is in the row above the waveform.");

            ui.separator();
            help::section(ui, "EQ (all channels)", "process.eq");
            eq_editor(ui, "master", &mut p.eq);
            if !p.eq.is_empty() {
                eq_curve(ui, &p.eq);
            }

            ui.separator();
            help::section(ui, "Plugins (VST3, CLAP, VST2, AU)", "process.plugins");
            ui.horizontal_wrapped(|ui| {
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
            ui.weak(
                "The master chain runs after the EQ. Each track can have its own chain too (its FX button). Each plugin opens in its own window; the sliders work too.",
            );

            ui.separator();
            help::section(ui, "Level", "process.level");
            ui.horizontal_wrapped(|ui| {
                let l = ui.label("Normalize to").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::Off, "off").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::Lufs, "loudness").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::Peak, "sample peak").help("process.normalize");
                ui.radio_value(&mut p.norm, NormKind::TruePeak, "true peak").help("process.normalize");
                match p.norm {
                    NormKind::Lufs => {
                        ui.add(egui::DragValue::new(&mut p.lufs).range(-40.0..=0.0).speed(0.1).suffix(" LUFS"))
                            .labelled_by(l.id)
                            .help("process.normalize");
                    }
                    NormKind::Peak | NormKind::TruePeak => {
                        ui.add(egui::DragValue::new(&mut p.peak).range(-20.0..=0.0).speed(0.1).suffix(" dB"))
                            .labelled_by(l.id)
                            .help("process.normalize");
                    }
                    NormKind::Off => {}
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut p.per_track, "each track on its own").help("process.per_track");
                let c = ui.checkbox(&mut p.ceiling_on, "True-peak ceiling").help("process.ceiling");
                ui.add_enabled(
                    p.ceiling_on,
                    egui::DragValue::new(&mut p.ceiling).range(-20.0..=0.0).speed(0.1).suffix(" dBTP"),
                )
                .labelled_by(c.id)
                .help("process.ceiling");
                let l = ui.label("Extra gain").help("process.extra_gain");
                ui.add(egui::DragValue::new(&mut p.gain).range(-40.0..=40.0).speed(0.1).suffix(" dB"))
                    .labelled_by(l.id)
                    .help("process.extra_gain");
            });
            ui.weak("Common targets: -14 LUFS streaming, -16 LUFS portable/podcast, -23 LUFS broadcast (EBU R128). Normalizing is worked out when you render.");
            if ui.add_enabled(!busy, egui::Button::new("Measure levels")).help("process.measure").clicked() {
                measure = true;
            }
        });

        // Picking tracks in the list, and their right-click menu (the same
        // as the Editor's lanes and strips).
        for (i, r) in &picks {
            if r.clicked() {
                crate::tracks::click(&mut self.process, *i, ui.input(|inp| inp.modifiers));
            }
            if r.secondary_clicked() {
                crate::tracks::right_click(&mut self.process, *i);
            }
            r.context_menu(|ui| {
                track_op = track_op.or(crate::tracks::menu(ui, &self.process));
            });
        }
        if let Some(op) = track_op {
            let n_ch = self.process.tracks.iter().flat_map(|t| t.channels()).max().map_or(0, |c| c + 1);
            let msg = crate::tracks::apply(&mut self.process, op, n_ch);
            if !msg.is_empty() {
                self.editor.message = msg;
            }
        }
        if let Some(t) = open_fx {
            self.process.fx_open = Some(t);
        }
        if scan {
            self.scan_plugins(ctx);
        }
        if measure {
            self.measure_levels(ctx);
        }
    }

    /// Measure the recording's files: loudness, sample peak, true peak.
    fn measure_levels(&mut self, ctx: &egui::Context) {
        let rec = self.editor.recording().clone();
        let files: Vec<PathBuf> = rec.layout.iter().flatten().cloned().collect();
        if files.is_empty() {
            return;
        }
        // Picked channels count across the recording's tracks; with one track
        // they are each file's own.
        let ch = if rec.layout.len() == 1 { rec.channels.clone() } else { None };
        self.start(ctx, "Levels", move |r| match effects::measure(&files, ch.as_deref()) {
            Ok(m) => {
                r.line(format!("{:>8} {:>8} {:>8}  file", "LUFS", "peak", "TP"));
                for (f, l, p, t) in &m.files {
                    r.line(format!("{:>8} {:>8} {:>8}  {}", l.map_or("-".into(), db), db(*p), db(*t), f.display()));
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

    /// Bring every open plugin window's settings into its slot, so a saved
    /// project has them.
    pub(crate) fn capture_plugin_states(&mut self) {
        let p = &mut self.process;
        for w in &p.windows {
            let slot = slot_at(&w.place, w.index, &mut p.plugins, &mut p.tracks, &mut p.groups);
            if let (Some(slot), Some(ui)) = (slot, w.ui.upgrade()) {
                if let Ok(st) = ui.save_state() {
                    slot.state = Some(st);
                    slot.params.clear();
                }
            }
        }
    }

    /// Files with more than two channels in the Files list (polywavs from
    /// multitrack recorders).
    pub(crate) fn polywav_files(&mut self) -> Vec<PathBuf> {
        // Worked out again when the list, or what is known about its files, changes.
        let key: Vec<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
        if key != self.poly.seen || self.poly.seen_gen != self.meta_gen {
            // From the details read in the background, without opening files here.
            self.poly.candidates = self
                .files
                .iter()
                .filter(|f| {
                    f.meta.as_ref().is_some_and(|m| {
                        m.kind == Some(audio::AudioKind::Wav) && m.format.is_some_and(|f| f.channels > 2)
                    })
                })
                .map(|f| f.path.clone())
                .collect();
            self.poly.seen_gen = self.meta_gen;
            self.poly.seen = key;
            if !self.poly.file.as_ref().is_some_and(|f| self.poly.candidates.contains(f)) {
                self.poly.file = self.poly.candidates.first().cloned();
                self.poly.channels.clear();
            }
        }
        self.poly.candidates.clone()
    }

    /// The Files tab's panel for polywav files: pick the channels to edit,
    /// or write them out as ISO tracks.
    pub(crate) fn polywav_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        help::section(ui, "Polywav channels", "tab.polywav");
        ui.label(
            "Multitrack recorders (Sound Devices, Zoom, Tascam…) write one WAV holding every input. Pick the \
             channels you want to work on in the Editor, or write them out as separate ISO files.",
        );
        let busy = self.busy();
        let wavs = self.polywav_files();
        ui.horizontal_wrapped(|ui| {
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
                ui.checkbox(&mut c.selected, "")
                    .accessible_name(format!("Select channel {}", i + 1))
                    .help("polywav.select");
                ui.label((i + 1).to_string());
                ui.label(if c.name.is_empty() { "—" } else { &c.name });
                ui.label(db(c.peak_db));
                ui.label(db(c.rms_db));
                ui.end_row();
            }
        });
        let chosen: Vec<usize> =
            self.poly.channels.iter().enumerate().filter(|(_, c)| c.selected).map(|(i, _)| i).collect();
        ui.horizontal_wrapped(|ui| {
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
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!chosen.is_empty(), egui::Button::new("Edit these channels in the Editor"))
                .help("polywav.use_in_editor")
                .clicked()
            {
                // The file with any parts it was split into, from the Files list.
                let layout = self.group_parts(&self.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>());
                let track = layout.into_iter().find(|t| t.contains(&file)).unwrap_or_else(|| vec![file.clone()]);
                self.editor
                    .set_recording(crate::editor::Recording { layout: vec![track], channels: Some(chosen.clone()) });
                self.tab = Tab::Editor;
            }
            ui.weak("Polywav parts the recorder split at its size limit come along too.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("ISO tracks as").help("polywav.export");
            ui.radio_value(&mut self.poly.iso_flac, true, "FLAC").help("polywav.export");
            ui.radio_value(&mut self.poly.iso_flac, false, "WAV").help("polywav.export");
        });
        pick_dir_button(ui, "ISO folder:", "polywav.out_dir", &mut self.poly.iso_dir);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy && !chosen.is_empty(), egui::Button::new("Export ISO tracks"))
                .help("polywav.export")
                .clicked()
            {
                let groups: Vec<Vec<usize>> =
                    if self.poly.together { vec![chosen.clone()] } else { chosen.iter().map(|&c| vec![c]).collect() };
                let spec = OutputSpec {
                    format: if self.poly.iso_flac { OutputFormat::Flac } else { OutputFormat::Wav },
                    dir: self.poly.iso_dir.clone(),
                    ..Default::default()
                };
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
            ui.weak("32-bit float audio needs WAV (FLAC holds up to 24 bits).");
        });
    }
}

/// Rows of EQ bands with add/remove buttons.
/// A plugin chain: add, reorder, bypass and remove plugins, open their own
/// windows, and show sliders for those without one. Returns true when the person asked to look for plugins.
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
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!busy, egui::Button::new(if scanned { "Rescan" } else { "Find plugins" }))
            .help("process.find_plugins")
            .clicked()
        {
            scan = true;
        }
        if !available.is_empty() {
            plugin_picker(ui, id, available, pick);
            if ui.button("Add").help("process.plugin_add").clicked() {
                if let Some(info) = available.get(*pick).cloned() {
                    match plug::load(&info) {
                        Ok(inst) => {
                            error.clear();
                            // Show its own window straight away, as recording programs do.
                            if inst.ui().is_some() {
                                if let Err(e) = open_window(place, slots.len(), &info, inst.as_ref(), windows) {
                                    window_failed(ui, place, &info);
                                    *error = e.to_string();
                                }
                            }
                            slots.push(PluginSlot::new(info));
                            live.resize_with(slots.len() - 1, || None);
                            live.push(Some(inst));
                        }
                        Err(e) => *error = e.to_string(),
                    }
                }
            }
        } else if scanned {
            ui.label("No effect plugins (VST3, CLAP, VST2 or Audio Units) found in the plugin folders.");
        } else {
            ui.weak(
                "Find plugins first: it looks in the standard VST3, CLAP and VST2 folders and your own, and for Audio Units on a Mac.",
            );
        }
    });
    scan |= plugin_folders_ui(ui, id, busy, error);
    if !error.is_empty() {
        ui.colored_label(crate::theme::error(ui), error.as_str());
    }
    if slots.is_empty() {
        ui.weak("No plugins in this chain yet.");
    }
    live.resize_with(slots.len(), || None);
    let mut remove = None;
    let mut swap = None;
    let n = slots.len();
    for (i, (slot, live)) in slots.iter_mut().zip(live.iter_mut()).enumerate() {
        ui.horizontal_wrapped(|ui| {
            let mut on = !slot.bypass;
            if ui
                .checkbox(&mut on, "")
                .accessible_name(format!("{} on", slot.plugin.name))
                .help("process.plugin_bypass")
                .changed()
            {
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
            if crate::icons::delete(ui, "Delete this plugin and its settings").help("process.plugin_delete").clicked() {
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
            ui.colored_label(crate::theme::error(ui), "couldn't load this plugin");
            continue;
        };
        if inst.ui().is_some() && ui.button("Open plugin window").help("process.plugin_window").clicked() {
            if let Err(e) = open_window(place, i, &slot.plugin, inst.as_ref(), windows) {
                window_failed(ui, place, &slot.plugin);
                *error = e.to_string();
            }
        }
        // A plugin's own window is the way to set it. The plain sliders are
        // only for a plugin that has no window, or whose window wouldn't
        // open (on Linux without X11, say): without them it couldn't be set.
        if inst.ui().is_some() && !has_window_failed(ui, place, &slot.plugin) {
            continue;
        }
        let settings = egui::CollapsingHeader::new("Settings").id_salt(("plugset", id, i)).show(ui, |ui| {
            egui::Grid::new(("plugparams", id, i)).show(ui, |ui| {
                for pi in inst.params().into_iter().filter(|p| !p.hidden && !p.read_only && !p.bypass) {
                    let mut v = inst.param(pi.id);
                    let l = ui.label(&pi.name);
                    let text = inst.param_text(pi.id, v);
                    let slider = egui::Slider::new(&mut v, 0.0..=1.0).show_value(false).text(text);
                    let slider = if pi.steps > 0 { slider.step_by(1.0 / pi.steps as f64) } else { slider };
                    if ui.add(slider).labelled_by(l.id).changed() {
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
        // Positions change: close this chain's plugin windows, keeping what
        // was set in them first, as closing a window does.
        windows.retain(|w| {
            if w.place != place {
                return true;
            }
            if let Some(u) = w.ui.upgrade() {
                if let Some(slot) = slots.get_mut(w.index).filter(|s| s.plugin.id == w.plugin) {
                    keep_window_settings(slot, u.as_ref(), w.playing);
                }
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

/// How the plugin list groups the plugins found.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Grouping {
    /// By the kinds of effect they report ([`PluginInfo::kinds`]).
    #[default]
    Kind,
    /// By their maker (the vendor they report).
    Maker,
    /// One list, A to Z.
    Name,
}

/// The heading for plugins that report no kind of effect.
const OTHER_EFFECTS: &str = "Other effects";

/// The plugins in `available` that match `search`, in the groups the list
/// shows them in: each group's heading (empty for [`Grouping::Name`]) and
/// its plugins, A to Z. With [`Grouping::Kind`] a plugin of several kinds
/// is in each of their groups, and one that reports none is under
/// [`OTHER_EFFECTS`], last.
fn plugin_groups(available: &[PluginInfo], search: &str, grouping: Grouping) -> Vec<(String, Vec<usize>)> {
    let mut groups: std::collections::BTreeMap<(bool, String), (String, Vec<usize>)> = Default::default();
    for (i, info) in available.iter().enumerate().filter(|(_, p)| p.matches(search)) {
        let heads: Vec<(bool, String)> = match grouping {
            Grouping::Kind => {
                let kinds = info.kinds();
                if kinds.is_empty() {
                    vec![(true, OTHER_EFFECTS.to_string())]
                } else {
                    kinds.into_iter().map(|k| (false, k.to_string())).collect()
                }
            }
            Grouping::Maker if info.vendor.trim().is_empty() => vec![(true, "Maker not given".to_string())],
            Grouping::Maker => vec![(false, info.vendor.trim().to_string())],
            Grouping::Name => vec![(false, String::new())],
        };
        for (last, head) in heads {
            groups.entry((last, head.to_lowercase())).or_insert_with(|| (head, Vec::new())).1.push(i);
        }
    }
    let mut out: Vec<(String, Vec<usize>)> = groups.into_values().collect();
    for (_, v) in &mut out {
        v.sort_by_cached_key(|&i| (available[i].name.to_lowercase(), available[i].format.name()));
    }
    out
}

/// The list of plugins found, as a drop-down with a search box: typing
/// narrows the list to the plugins whose name, maker or kind contains what
/// was typed, and the list is grouped by kind of effect, by maker, or not
/// at all. Enter picks the first plugin shown.
fn plugin_picker(ui: &mut egui::Ui, id: &str, available: &[PluginInfo], pick: &mut usize) {
    let search_id = egui::Id::unique(("plugsearch", id));
    // One choice of grouping for every chain, kept while TaperBench runs.
    let group_id = egui::Id::unique("plugin-grouping");
    let label = available.get(*pick).map_or(String::new(), |i| i.to_string());
    egui::ComboBox::from_id_salt(("plugpick", id))
        .selected_text(label)
        .width(300.0)
        .height(520.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let mut search: String = ui.data(|d| d.get_temp(search_id)).unwrap_or_default();
            let mut grouping: Grouping = ui.data(|d| d.get_temp(group_id)).unwrap_or_default();
            let typed = ui.add(
                egui::TextEdit::singleline(&mut search)
                    .hint_text("Search: name, maker or kind")
                    .desired_width(f32::INFINITY),
            );
            typed.clone().help("process.plugin_search");
            // Typing goes straight into the search box when the list opens.
            if ui.memory(|m| m.focused().is_none()) {
                typed.request_focus();
            }
            ui.horizontal(|ui| {
                ui.label("Group by").help("process.plugin_search");
                ui.radio_value(&mut grouping, Grouping::Kind, "kind").help("process.plugin_search");
                ui.radio_value(&mut grouping, Grouping::Maker, "maker").help("process.plugin_search");
                ui.radio_value(&mut grouping, Grouping::Name, "none").help("process.plugin_search");
            });
            let groups = plugin_groups(available, &search, grouping);
            let shown: std::collections::BTreeSet<usize> = groups.iter().flat_map(|(_, v)| v.iter().copied()).collect();
            ui.weak(if search.trim().is_empty() {
                format!("{} plugins", available.len())
            } else {
                format!("{} of {} plugins", shown.len(), available.len())
            });
            ui.separator();
            let mut chosen = None;
            if (typed.has_focus() || typed.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                chosen = groups.first().and_then(|(_, v)| v.first().copied());
            }
            egui::ScrollArea::vertical().id_salt(("plugpicklist", id)).max_height(380.0).show(ui, |ui| {
                if groups.is_empty() {
                    ui.weak("No plugin matches.");
                }
                for (head, items) in &groups {
                    if !head.is_empty() {
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(head).strong());
                    }
                    for &i in items {
                        let r = ui.selectable_label(*pick == i, available[i].to_string());
                        if r.clicked() {
                            chosen = Some(i);
                        }
                    }
                }
            });
            if let Some(i) = chosen {
                *pick = i;
                search.clear();
                ui.close();
            }
            ui.data_mut(|d| {
                d.insert_temp(search_id, search);
                d.insert_temp(group_id, grouping);
            });
        })
        .response
        .accessible_name("Plugin to add")
        .help("process.plugin_pick");
}

/// The "Plugin folders" section under the plugin list: the folders you
/// added (with a trash can each), **Add folder**, and the standard folders
/// searched anyway. Returns true when the list changed, so the plugins are
/// looked for again.
fn plugin_folders_ui(ui: &mut egui::Ui, id: &str, busy: bool, error: &mut String) -> bool {
    let mut changed = false;
    let header = egui::CollapsingHeader::new("Plugin folders").id_salt(("plugfolders", id)).show(ui, |ui| {
        let yours = plug::user_dirs();
        if yours.is_empty() {
            ui.weak("None of your own yet.");
        }
        for d in &yours {
            ui.horizontal(|ui| {
                if crate::icons::delete(ui, "Stop looking in this folder").help("process.plugin_folders").clicked() {
                    match plug::remove_user_dir(d) {
                        Ok(_) => changed = true,
                        Err(e) => *error = e.to_string(),
                    }
                }
                let text = egui::RichText::new(d.display().to_string());
                ui.label(if d.is_dir() { text } else { text.weak().strikethrough() });
            });
        }
        if ui.add_enabled(!busy, egui::Button::new("Add folder…")).help("process.plugin_folders").clicked() {
            if let Some(d) = rfd::FileDialog::new().set_title("A folder with VST3, CLAP or VST2 plugins").pick_folder()
            {
                match plug::add_user_dir(&d) {
                    Ok(_) => changed = true,
                    Err(e) => *error = e.to_string(),
                }
            }
        }
        ui.add_space(4.0);
        ui.weak("Always searched (greyed out when not on this computer):");
        let mut formats = vec![plug::Format::Vst3, plug::Format::Clap, plug::Format::Vst2];
        if cfg!(target_os = "macos") {
            formats.push(plug::Format::AudioUnit);
        }
        for f in formats {
            for d in plug::standard_dirs(f) {
                let text = egui::RichText::new(format!("{:<5} {}", f.name(), d.display())).monospace();
                ui.label(if d.is_dir() { text } else { text.weak() });
            }
        }
    });
    header.header_response.help("process.plugin_folders");
    changed
}

/// Where we note that a plugin's own window wouldn't open, for this run.
fn window_failed_id(place: &str, plugin: &PluginInfo) -> egui::Id {
    egui::Id::unique(("plugwinfailed", place, &plugin.id))
}

/// Note that `plugin`'s window wouldn't open, so its sliders show instead.
fn window_failed(ui: &egui::Ui, place: &str, plugin: &PluginInfo) {
    ui.ctx().data_mut(|d| d.insert_temp(window_failed_id(place, plugin), true));
}

fn has_window_failed(ui: &egui::Ui, place: &str, plugin: &PluginInfo) -> bool {
    ui.ctx().data(|d| d.get_temp::<bool>(window_failed_id(place, plugin)).unwrap_or(false))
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

/// Carry what was set in a plugin's own window into its slot: the parameter
/// changes not picked up yet, then the plugin's whole state (settings that
/// aren't parameters, such as curves and modes, too).
///
/// The parameters are folded into the state only when the window was on the
/// instance that plays. The GUI's copy never processes audio, and a VST3
/// plugin with a separate controller only passes a window's changes to its
/// processor (whose state is saved) while processing, so the copy's state
/// can miss them: they stay in the slot, applied on top of the state.
fn keep_window_settings(slot: &mut PluginSlot, ui: &dyn plug::PluginUi, playing: bool) {
    for (id, v) in ui.take_edits() {
        slot.params.retain(|(i, _)| *i != id);
        slot.params.push((id, v));
    }
    if let Ok(st) = ui.save_state() {
        slot.state = Some(st);
        if playing {
            slot.params.clear();
        }
    }
}

/// Where a chain's plugins run in live playback. A group's run once for
/// each of its tracks; its plugins' windows show the first track's.
fn place_of(target: FxTarget, tracks: &[Track]) -> String {
    match target {
        FxTarget::Master => "master".into(),
        FxTarget::Track(i) => tracks.get(i).map_or(String::new(), |t| format!("track {}", t.channel)),
        FxTarget::Group(g) => tracks
            .iter()
            .find(|t| t.group == Some(g))
            .map_or_else(|| format!("group {g}"), |t| format!("track {}", t.channel)),
    }
}

/// The plugin slot a window at `place` shows: the master's, a track's own,
/// or, for a track in a group, the group's (which every track of the
/// group runs).
fn slot_at<'a>(
    place: &str,
    index: usize,
    master: &'a mut [PluginSlot],
    tracks: &'a mut [Track],
    groups: &'a mut [FxGroup],
) -> Option<&'a mut PluginSlot> {
    if place == "master" {
        return master.get_mut(index);
    }
    if let Some(g) = place.strip_prefix("group ").and_then(|g| g.parse::<usize>().ok()) {
        return groups.get_mut(g)?.plugins.get_mut(index);
    }
    let t = tracks.iter_mut().find(|t| format!("track {}", t.channel) == place)?;
    match t.group {
        Some(g) if g < groups.len() => groups[g].plugins.get_mut(index),
        _ => t.plugins.get_mut(index),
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
            let slot = slot_at(&w.place, w.index, &mut p.plugins, &mut p.tracks, &mut p.groups);
            let (Some(slot), Some(ui)) = (slot, w.ui.upgrade()) else { return false };
            if slot.plugin.id != w.plugin {
                ui.close();
                return false;
            }
            let Some(open) = ui.poll() else { return false };
            if !open {
                keep_window_settings(slot, ui.as_ref(), w.playing);
                return false;
            }
            for (id, v) in ui.take_edits() {
                slot.params.retain(|(i, _)| *i != id);
                slot.params.push((id, v));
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
                    format!("FX: Track {} {label}", t.channel_text())
                }
                None => {
                    p.fx_open = None;
                    return;
                }
            },
            FxTarget::Group(g) => match p.groups.get(g) {
                Some(group) => {
                    let n = p.tracks.iter().filter(|t| t.group == Some(g)).count();
                    format!("FX: {} ({n} track{})", group.name, if n == 1 { "" } else { "s" })
                }
                None => {
                    p.fx_open = None;
                    return;
                }
            },
        };
        p.track_live.resize_with(p.tracks.len(), Vec::new);
        p.group_live.resize_with(p.groups.len(), Vec::new);
        let mut open = true;
        let mut scan = false;
        // A window of its own, which can be moved anywhere (even outside
        // TaperBench's window).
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
                let members: Vec<String> = match target {
                    FxTarget::Group(g) => p
                        .tracks
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.group == Some(g))
                        .map(|(i, t)| {
                            let label = p.labels.get(i).map(String::as_str).unwrap_or_default();
                            format!("{} {label}", t.channel_text()).trim().to_string()
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                if let FxTarget::Group(g) = target {
                    ui.horizontal(|ui| {
                        let l = ui.label("Group name").help("mixer.fx_group");
                        ui.add(egui::TextEdit::singleline(&mut p.groups[g].name).desired_width(200.0))
                            .labelled_by(l.id)
                            .help("mixer.fx_group");
                    });
                }
                let ProcessState {
                    tracks,
                    groups,
                    plugins,
                    live,
                    track_live,
                    group_live,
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
                    FxTarget::Group(g) => {
                        let on = !groups[g].fx_bypass;
                        (&mut groups[g].plugins, &mut group_live[g], on)
                    }
                };
                let mut on_now = on;
                ui.horizontal(|ui| {
                    ui.checkbox(&mut on_now, "Chain on").help("mixer.fx_chain_on");
                    let active = slots.iter().filter(|s| !s.bypass).count();
                    ui.weak(format!("{} plugin{}, {active} on", slots.len(), if slots.len() == 1 { "" } else { "s" }));
                });
                if !members.is_empty() {
                    ui.label(format!("Shared by {}", members.join(", "))).help("mixer.fx_group");
                }
                ui.separator();
                // The note below stays in view however long the chain gets.
                let note_h = 4.0 * ui.text_style_height(&egui::TextStyle::Body);
                let list_h = (ui.available_height() - note_h).max(80.0);
                egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(list_h).show(ui, |ui| {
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
                    "You hear the plugins as the Editor plays (with \"Hear the processing\" on), and \
                     they're applied when you render. Adding a plugin may cause a short gap \
                     in the sound; changing settings or switching plugins on and off doesn't.",
                );
                if on_now != on {
                    match target {
                        FxTarget::Master => p.master_fx_on = on_now,
                        FxTarget::Track(i) => {
                            p.tracks[i].fx_bypass = !on_now;
                            p.mixer_on = true;
                        }
                        FxTarget::Group(g) => {
                            p.groups[g].fx_bypass = !on_now;
                            p.mixer_on = true;
                        }
                    }
                }
                if matches!(target, FxTarget::Track(_) | FxTarget::Group(_)) && !p.tracks.is_empty() {
                    // Track plugins only run through the mixer.
                    if p.tracks.iter().any(|t| !t.plugins.is_empty()) || p.groups.iter().any(|g| !g.plugins.is_empty())
                    {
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
                .accessible_name(format!("Band {} type", i + 1))
                .help("eq.kind");
            let speed = b.freq * 0.01;
            ui.add(egui::DragValue::new(&mut b.freq).range(10.0..=40_000.0).speed(speed).suffix(" Hz"))
                .accessible_name(format!("Band {} frequency", i + 1))
                .help("eq.freq");
            if b.kind.has_gain() {
                ui.add(egui::DragValue::new(&mut b.gain_db).range(-24.0..=24.0).speed(0.1).suffix(" dB"))
                    .accessible_name(format!("Band {} gain", i + 1))
                    .help("eq.gain");
            }
            let l = ui.label("Q").help("eq.q");
            ui.add(egui::DragValue::new(&mut b.q).range(0.1..=20.0).speed(0.01))
                .accessible_name(format!("Band {} Q", i + 1))
                .labelled_by(l.id)
                .help("eq.q");
            if crate::icons::delete(ui, "Delete this band").help("eq.remove").clicked() {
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

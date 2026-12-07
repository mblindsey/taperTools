//! The Record tab: record a show straight from an audio interface.
//!
//! Pick the interface, the sample rate and bit depth, and which of its
//! inputs to record (each with a name, saved in the file for the Editor and
//! other software). Every input has a live level meter with a clip light
//! as soon as the input is open, so levels can be set before pressing
//! Record. While recording, S or M drops a marker that becomes a split in
//! the Editor.
//!
//! The files are WAV (a polywav for more than two inputs), written so that
//! a crash or power cut loses at most a couple of seconds, split at 2 GB or
//! 4 GB like a field recorder's (or one RF64 file), and the take stops by
//! itself before the disk fills. See [`taper_core::record`] for the file
//! side and [`engine`] for the audio side. A finished take lands in the
//! Files list, ready to open in the Editor.

pub(crate) mod engine;

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use super::*;
use crate::editor::meter::{TrackMeter, CLIP_RED};
use engine::{Depth, DeviceInfo, Engine, TakeResult};
use taper_core::record::{self as rec, LocalTime, SplitAt, TakeSettings, TakeWriter, Unfinished};

const WARN: egui::Color32 = egui::Color32::from_rgb(235, 170, 60);

pub(crate) struct RecordState {
    devices: Vec<DeviceInfo>,
    scan: Option<Receiver<(Vec<DeviceInfo>, Option<String>)>>,
    scanned: bool,
    pub(crate) device: String,
    pub(crate) rate: u32,
    pub(crate) depth: Depth,
    /// How many of the device's inputs to open.
    pub(crate) inputs: u16,
    /// Per device input: record it, and its name.
    pub(crate) chan_on: Vec<bool>,
    pub(crate) chan_names: Vec<String>,
    pub(crate) folder: PathBuf,
    /// Take name; empty means one from the date and time when Record is pressed.
    pub(crate) name: String,
    pub(crate) split: SplitAt,
    engine: Option<Engine>,
    meters: Vec<TrackMeter>,
    /// Highest peak per input since the meters were reset, dBFS.
    maxes: Vec<f32>,
    /// Clip counts already shown, per input.
    clips_seen: Vec<u64>,
    message: String,
    /// Interrupted takes found in the folder, and the folder looked in.
    unfinished: Vec<Unfinished>,
    looked_in: Option<PathBuf>,
    free: Option<u64>,
    free_checked: Option<Instant>,
    /// The last take, for Open in the Editor.
    pub(crate) last: Option<TakeResult>,
    started: Option<Instant>,
    /// Ask before quitting while recording.
    pub(crate) confirm_quit: bool,
}

impl Default for RecordState {
    fn default() -> Self {
        let folder = dirs::audio_dir()
            .or_else(dirs::home_dir)
            .map(|d| d.join("TaperTools Recordings"))
            .unwrap_or_else(|| PathBuf::from("TaperTools Recordings"));
        RecordState {
            devices: Vec::new(),
            scan: None,
            scanned: false,
            device: String::new(),
            rate: 48000,
            depth: Depth::I24,
            inputs: 2,
            chan_on: Vec::new(),
            chan_names: Vec::new(),
            folder,
            name: String::new(),
            split: SplitAt::TwoGb,
            engine: None,
            meters: Vec::new(),
            maxes: Vec::new(),
            clips_seen: Vec::new(),
            message: String::new(),
            unfinished: Vec::new(),
            looked_in: None,
            free: None,
            free_checked: None,
            last: None,
            started: None,
            confirm_quit: false,
        }
    }
}

/// `1:02:03`
fn clock(secs: u64) -> String {
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// `3.4 GB`
fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

/// `5 h 20 min`
fn duration_words(secs: u64) -> String {
    if secs >= 3600 {
        format!("{} h {:02} min", secs / 3600, secs / 60 % 60)
    } else {
        format!("{} min", secs / 60)
    }
}

impl RecordState {
    pub(crate) fn is_recording(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.is_recording())
    }

    /// Elapsed time of the take being recorded, for the tab bar.
    pub(crate) fn elapsed(&self) -> Option<u64> {
        let e = self.engine.as_ref().filter(|e| e.is_recording())?;
        let s = e.status();
        let rate = e.rate.max(1) as u64;
        Some(if s.active { s.frames / rate } else { self.started.map(|t| t.elapsed().as_secs()).unwrap_or(0) })
    }

    /// Stop any take and close the input (quitting: files are finished first).
    pub(crate) fn shut_down(&mut self) {
        self.engine = None;
    }

    fn selected(&self) -> Vec<usize> {
        self.chan_on.iter().enumerate().filter(|(_, &on)| on).map(|(i, _)| i).collect()
    }

    fn device_info(&self) -> Option<&DeviceInfo> {
        self.devices.iter().find(|d| d.name == self.device)
    }

    fn rescan(&mut self) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(engine::list_inputs());
        });
        self.scan = Some(rx);
    }

    fn poll_scan(&mut self) {
        let Some(rx) = &self.scan else { return };
        let Ok((devs, default)) = rx.try_recv() else { return };
        self.scan = None;
        self.scanned = true;
        self.devices = devs;
        if self.device_info().is_none() {
            self.device = default
                .filter(|d| self.devices.iter().any(|x| &x.name == d))
                .or_else(|| self.devices.first().map(|d| d.name.clone()))
                .unwrap_or_default();
            self.fit_to_device();
        }
    }

    /// Make the rate and channel list fit the chosen device.
    fn fit_to_device(&mut self) {
        let Some(d) = self.device_info().cloned() else { return };
        if !d.rates.contains(&self.rate) {
            self.rate = d.default_rate.filter(|r| d.rates.contains(r)).or(d.rates.first().copied()).unwrap_or(48000);
        }
        if !d.counts.contains(&self.inputs) {
            self.inputs = d.default_count();
        }
        let n = self.inputs as usize;
        let had = self.chan_on.len();
        self.chan_on.resize(n, false);
        if had == 0 {
            // Start with the first two inputs (a stereo pair) ticked.
            for on in self.chan_on.iter_mut().take(2) {
                *on = true;
            }
        }
        self.chan_names.resize(n, String::new());
    }

    /// Open the input (for levels) with the current settings.
    fn open(&mut self, ctx: &egui::Context) {
        self.engine = None;
        match Engine::open(&self.device, self.rate, self.inputs, ctx.clone()) {
            Ok(e) => {
                self.meters = (0..e.channels).map(|_| TrackMeter::default()).collect();
                self.maxes = vec![f32::NEG_INFINITY; e.channels];
                self.clips_seen = vec![0; e.channels];
                if self.chan_on.len() < e.channels {
                    self.chan_on.resize(e.channels, false);
                    self.chan_names.resize(e.channels, String::new());
                }
                self.message = String::new();
                self.engine = Some(e);
            }
            Err(e) => self.message = format!("Couldn't open the input: {e}"),
        }
    }

    fn take_settings(&self) -> TakeSettings {
        let started = LocalTime::now();
        let sel = self.selected();
        let typed = self.name.trim();
        let typed = typed.strip_suffix(".wav").unwrap_or(typed);
        let name = taper_core::util::safe_file_name(typed, '-');
        let name = if name.is_empty() {
            // Two takes in the same minute: rec-..._2104, then rec-..._2104-2.
            let base = started.take_name();
            (1..)
                .map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") })
                .find(|n| {
                    !self.folder.join(format!("{n}.wav")).exists()
                        && !self.folder.join(format!("{n}.{}", rec::MARKER_EXT)).exists()
                })
                .unwrap_or(base)
        } else {
            name
        };
        TakeSettings {
            folder: self.folder.clone(),
            name,
            format: self.depth.format(self.rate, sel.len() as u16),
            channel_names: sel.iter().map(|&c| self.chan_names.get(c).cloned().unwrap_or_default()).collect(),
            split: self.split,
            description: format!("Recorded from {}", self.device),
            started,
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let sel = self.selected();
        if sel.is_empty() {
            self.message = "Tick at least one input to record.".into();
            return;
        }
        if self.engine.is_none() {
            self.open(ctx);
        }
        let Some(e) = &self.engine else { return };
        let settings = self.take_settings();
        match TakeWriter::create(settings).and_then(|w| {
            e.start_take(w, &sel, self.depth).map_err(taper_core::error::Error::msg)?;
            Ok(())
        }) {
            Ok(()) => {
                self.message = String::new();
                self.started = Some(Instant::now());
                self.last = None;
                // A new take gets a new automatic name next time.
            }
            Err(e) => self.message = format!("Couldn't start recording: {e}"),
        }
    }

    fn check_free(&mut self) {
        if self.free_checked.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
            return;
        }
        self.free_checked = Some(Instant::now());
        // The folder may not exist yet: ask about the nearest one that does.
        let mut p = self.folder.as_path();
        while !p.exists() {
            match p.parent() {
                Some(q) => p = q,
                None => break,
            }
        }
        self.free = rec::free_space(p);
        if self.looked_in.as_ref() != Some(&self.folder) {
            self.looked_in = Some(self.folder.clone());
            self.unfinished = rec::find_unfinished(&self.folder);
        }
    }
}

impl App {
    pub(crate) fn record_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let r = &mut self.record;
        if !r.scanned && r.scan.is_none() {
            r.rescan();
        }
        r.poll_scan();
        r.check_free();
        if let Some(done) = r.engine.as_ref().and_then(|e| e.take_finished()) {
            self.take_done(done);
        }
        let r = &mut self.record;
        let recording = r.is_recording();
        // Keep the meters and clock moving.
        if r.engine.is_some() || r.scan.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        help::heading(ui, "Record", "record.tab");
        ui.add_space(4.0);

        // ---- input
        ui.add_enabled_ui(!recording, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Audio interface").help("record.device");
                let before = (r.device.clone(), r.rate, r.inputs);
                egui::ComboBox::from_id_salt("rec-device")
                    .width(280.0)
                    .selected_text(if r.device.is_empty() { "(none found)".to_string() } else { r.device.clone() })
                    .show_ui(ui, |ui| {
                        for d in &r.devices {
                            let ins =
                                if d.counts.len() > 1 { "any number of".to_string() } else { d.channels.to_string() };
                            ui.selectable_value(&mut r.device, d.name.clone(), format!("{}  ({ins} inputs)", d.name));
                        }
                    })
                    .response
                    .help("record.device");
                if ui.button("Refresh").help("record.refresh").clicked() {
                    r.engine = None;
                    r.rescan();
                }
                if r.scan.is_some() {
                    ui.spinner();
                }
                ui.separator();
                ui.label("Sample rate").help("record.rate");
                let rates = r.device_info().map(|d| d.rates.clone()).unwrap_or_default();
                egui::ComboBox::from_id_salt("rec-rate")
                    .selected_text(format!("{} Hz", r.rate))
                    .show_ui(ui, |ui| {
                        for rate in rates {
                            ui.selectable_value(&mut r.rate, rate, format!("{rate} Hz"));
                        }
                    })
                    .response
                    .help("record.rate");
                let counts = r.device_info().map(|d| d.counts.clone()).unwrap_or_default();
                if counts.len() > 1 {
                    ui.separator();
                    ui.label("Inputs").help("record.input_count");
                    egui::ComboBox::from_id_salt("rec-inputs-count")
                        .selected_text(r.inputs.to_string())
                        .show_ui(ui, |ui| {
                            for n in counts {
                                ui.selectable_value(&mut r.inputs, n, n.to_string());
                            }
                        })
                        .response
                        .help("record.input_count");
                }
                ui.separator();
                ui.label("Bit depth").help("record.depth");
                for d in Depth::ALL {
                    ui.radio_value(&mut r.depth, d, d.label()).help("record.depth");
                }
                if before.0 != r.device {
                    r.chan_on.clear();
                    r.chan_names.clear();
                    r.fit_to_device();
                } else if before.2 != r.inputs {
                    r.chan_on.resize(r.inputs as usize, false);
                    r.chan_names.resize(r.inputs as usize, String::new());
                }
                if before != (r.device.clone(), r.rate, r.inputs) && r.engine.is_some() {
                    // Settings changed while showing levels: reopen with them.
                    r.open(ctx);
                }
            });
        });
        if r.scanned && r.devices.is_empty() {
            ui.colored_label(WARN, "No audio inputs found. Plug in the interface and press Refresh.");
        }

        // ---- transport
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let big = |t: &str| egui::RichText::new(t).size(16.0);
            if !recording {
                let label = if r.engine.is_some() { "Hide levels" } else { "Show levels" };
                if ui.add_enabled(!r.device.is_empty(), egui::Button::new(big(label))).help("record.monitor").clicked()
                {
                    if r.engine.is_some() {
                        r.engine = None;
                    } else {
                        r.open(ctx);
                    }
                }
                let rec_btn = egui::Button::new(big("Record").color(egui::Color32::WHITE))
                    .fill(egui::Color32::from_rgb(170, 30, 30));
                if ui.add_enabled(!r.device.is_empty(), rec_btn).help("record.record").clicked() {
                    r.start(ctx);
                }
            } else {
                if ui.button(big("Stop")).help("record.stop").clicked() {
                    if let Some(e) = &r.engine {
                        e.stop_take();
                    }
                }
                if ui.button(big("Add marker")).help("record.marker").clicked() {
                    if let Some(e) = &r.engine {
                        e.mark();
                    }
                }
            }
            ui.separator();
            let secs = r.elapsed().unwrap_or(0);
            let text = egui::RichText::new(clock(secs)).monospace().size(26.0);
            ui.label(if recording { text.color(CLIP_RED) } else { text.weak() }).help("record.clock");
            if let Some(e) = &r.engine {
                let s = e.status();
                if s.active {
                    let parts = s.parts.len();
                    ui.label(format!(
                        "{}  ·  {} file{}  ·  {} marker{}",
                        size(s.bytes),
                        parts,
                        if parts == 1 { "" } else { "s" },
                        s.markers,
                        if s.markers == 1 { "" } else { "s" }
                    ));
                }
            }
        });
        // Markers by key, as in the Editor.
        if recording && !ctx.egui_wants_keyboard_input() {
            let m = ctx.input(|i| (i.key_pressed(egui::Key::S) || i.key_pressed(egui::Key::M)) && !i.modifiers.command);
            if m {
                if let Some(e) = &r.engine {
                    e.mark();
                }
            }
        }

        // ---- warnings while recording
        if let Some(e) = &r.engine {
            if let Some(err) = e.stream_error() {
                ui.colored_label(CLIP_RED, format!("The audio interface reported a problem: {err}"));
            }
            if recording {
                let dropped = e.dropped();
                if dropped > 0 {
                    ui.colored_label(
                        CLIP_RED,
                        format!(
                            "Dropouts: {:.2} s of audio was lost because the disk couldn't keep up.",
                            dropped as f64 / e.rate as f64
                        ),
                    )
                    .help("record.dropouts");
                }
                if e.silent_for() > Duration::from_secs(2) {
                    ui.colored_label(CLIP_RED, "No audio is arriving from the interface. Is it still connected?");
                }
                let fill = e.buffer_fill();
                if fill > 0.5 {
                    ui.colored_label(WARN, format!("The disk is falling behind (buffer {:.0}% full).", fill * 100.0))
                        .help("record.dropouts");
                }
            }
        }
        if !r.message.is_empty() {
            ui.colored_label(WARN, &r.message);
        }

        // ---- the inputs, with meters
        ui.add_space(6.0);
        help::section(ui, "Inputs", "record.inputs");
        if let Some(e) = &r.engine {
            let levels = e.take_levels();
            let clips = e.clip_counts();
            for (i, m) in r.meters.iter_mut().enumerate() {
                let peak = levels.get(i).copied().unwrap_or(0.0);
                m.update(peak);
                // Three full-scale samples in a row (or an over) is a clip.
                if let (Some(&n), Some(seen)) = (clips.get(i), r.clips_seen.get_mut(i)) {
                    if n > *seen {
                        m.light();
                    }
                    *seen = n;
                }
                if peak > 0.0 {
                    r.maxes[i] = r.maxes[i].max(20.0 * peak.log10());
                }
            }
            ui.weak(format!(
                "{} sends {}. Click a meter, or its number, to clear its clip light and peak.",
                e.device, e.device_format
            ));
        } else {
            ui.weak("Press Show levels (or Record) to see each input's level.");
        }
        let n = r.chan_on.len();
        egui::ScrollArea::horizontal().id_salt("rec-inputs").show(ui, |ui| {
            ui.horizontal(|ui| {
                for c in 0..n {
                    ui.vertical(|ui| {
                        ui.set_width(84.0);
                        let m = r.maxes.get(c).copied().unwrap_or(f32::NEG_INFINITY);
                        let text = if m.is_finite() { format!("{m:+.1}") } else { "-inf".into() };
                        let color = if m >= -0.01 { CLIP_RED } else { ui.visuals().weak_text_color() };
                        let reset_peak = ui
                            .add(
                                egui::Label::new(egui::RichText::new(text).monospace().color(color))
                                    .sense(egui::Sense::click()),
                            )
                            .help("record.peak")
                            .clicked();
                        let meter_clicked = match r.meters.get_mut(c) {
                            Some(m) => m.show_with_help(ui, 150.0, "record.meter").clicked(),
                            None => {
                                TrackMeter::default().show_with_help(ui, 150.0, "record.meter");
                                false
                            }
                        };
                        if reset_peak || meter_clicked {
                            if let Some(m) = r.meters.get_mut(c) {
                                m.reset();
                            }
                            if let Some(x) = r.maxes.get_mut(c) {
                                *x = f32::NEG_INFINITY;
                            }
                        }
                        ui.add_enabled_ui(!recording, |ui| {
                            ui.checkbox(&mut r.chan_on[c], format!("In {}", c + 1)).help("record.channel");
                            ui.add(
                                egui::TextEdit::singleline(&mut r.chan_names[c]).hint_text("name").desired_width(76.0),
                            )
                            .help("record.channel_name");
                        });
                    });
                }
            });
        });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!recording, |ui| {
                if ui.small_button("All").help("record.channel").clicked() {
                    r.chan_on.iter_mut().for_each(|c| *c = true);
                }
                if ui.small_button("None").help("record.channel").clicked() {
                    r.chan_on.iter_mut().for_each(|c| *c = false);
                }
            });
            let k = r.selected().len();
            let fmt = r.depth.format(r.rate, k.max(1) as u16);
            ui.weak(format!(
                "Recording {k} input{} as {}: {}/hour.",
                if k == 1 { "" } else { "s" },
                if k > 2 { "one polywav file" } else { "a WAV file" },
                size(fmt.bytes_per_sec() * 3600)
            ));
        });

        // ---- where it goes
        ui.add_space(6.0);
        help::section(ui, "Files", "record.files");
        ui.add_enabled_ui(!recording, |ui| {
            ui.horizontal(|ui| {
                ui.label("Save in").help("record.folder");
                ui.monospace(r.folder.display().to_string());
                if ui.button("Choose…").help("record.folder").clicked() {
                    if let Some(d) = rfd::FileDialog::new().set_directory(&r.folder).pick_folder() {
                        r.folder = d;
                        r.free_checked = None;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Take name").help("record.name");
                ui.add(
                    egui::TextEdit::singleline(&mut r.name)
                        .hint_text(LocalTime::now().take_name())
                        .desired_width(260.0),
                )
                .help("record.name");
                ui.weak(".wav");
            });
            ui.horizontal(|ui| {
                ui.label("Start a new file every").help("record.split");
                for s in [SplitAt::TwoGb, SplitAt::FourGb, SplitAt::Never] {
                    ui.radio_value(&mut r.split, s, s.label()).help("record.split");
                }
            });
        });
        let k = r.selected().len().max(1) as u16;
        let per_sec = r.depth.format(r.rate, k).bytes_per_sec();
        let free = r.engine.as_ref().and_then(|e| e.status().free).or(r.free);
        if let Some(free) = free {
            let left = free / per_sec.max(1);
            let text = format!("{} free: about {} of recording at these settings.", size(free), duration_words(left));
            let color = if left < 10 * 60 {
                CLIP_RED
            } else if left < 60 * 60 {
                WARN
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(color, text).help("record.space");
        }

        // ---- interrupted takes
        let mut recovered = None;
        for (i, t) in r.unfinished.iter().enumerate() {
            ui.horizontal(|ui| {
                let name = t.marker.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                ui.colored_label(
                    WARN,
                    format!(
                        "The take \"{name}\" was interrupted ({} file{}).",
                        t.parts.len(),
                        if t.parts.len() == 1 { "" } else { "s" }
                    ),
                );
                if ui.add_enabled(!recording, egui::Button::new("Recover")).help("record.recover").clicked() {
                    recovered = Some(i);
                }
            });
        }
        if let Some(i) = recovered {
            let t = r.unfinished.remove(i);
            match rec::recover_take(&t) {
                Ok(parts) => {
                    self.log.push(format!(
                        "Recovered {}",
                        parts.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
                    ));
                    self.add_paths(parts.clone());
                    self.record.last = Some(TakeResult { parts, ..Default::default() });
                }
                Err(e) => self.record.message = format!("Couldn't recover the take: {e}"),
            }
        }

        // ---- the last take
        let r = &mut self.record;
        if let Some(last) = r.last.clone() {
            ui.add_space(6.0);
            help::section(ui, "Last take", "record.last_take");
            if let Some(why) = &last.stopped_because {
                ui.colored_label(WARN, format!("Recording stopped by itself: {why}. Everything up to then is saved."));
            }
            if let Some(err) = &last.error {
                ui.colored_label(CLIP_RED, format!("Problem finishing the files: {err}"));
            }
            for p in &last.parts {
                ui.monospace(p.display().to_string());
            }
            if let Some(m) = &last.markers_file {
                ui.monospace(m.display().to_string());
            }
            ui.horizontal(|ui| {
                let can = !last.parts.is_empty();
                if ui.add_enabled(can, egui::Button::new("Open in the Editor")).help("record.open_in_editor").clicked()
                {
                    self.open_take(&last);
                }
                ui.weak("The take is also in the Files list.");
            });
        }
    }

    /// A take finished: say so, put it in the Files list.
    fn take_done(&mut self, done: TakeResult) {
        let secs = done.format.map(|f| done.frames / f.sample_rate.max(1) as u64).unwrap_or(0);
        self.log.push(format!(
            "Recorded {} ({}){}",
            done.parts.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" + "),
            clock(secs),
            done.stopped_because.as_ref().map(|w| format!(": stopped because {w}")).unwrap_or_default()
        ));
        if let Some(e) = &done.error {
            self.log.push(format!("FAILED  {e}"));
        }
        self.add_paths(done.parts.clone());
        self.status = format!("Recorded {}", clock(secs));
        self.record.started = None;
        // A new automatic name for the next take; a typed name is kept but
        // would clash, so clear it too.
        self.record.name.clear();
        self.record.last = Some(done);
    }

    /// Open a take in the Editor, its markers as splits.
    fn open_take(&mut self, take: &TakeResult) {
        let recording = editor::Recording { layout: vec![take.parts.clone()], channels: None };
        self.editor.set_recording(recording);
        let mut marks = vec![editor::Mark::at(0)];
        marks.extend(take.markers.iter().map(|&f| editor::Mark::at(f)));
        self.editor.marks = marks;
        self.tab = Tab::Editor;
    }

    /// Closing the window while recording asks first: Stop and quit
    /// finishes the take's files, Keep recording carries on.
    pub(crate) fn confirm_quit_while_recording(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.record.is_recording() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.record.confirm_quit = true;
        }
        if !self.record.confirm_quit {
            return;
        }
        egui::Window::new("Recording in progress")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("TaperTools is recording. Quitting stops the take; everything recorded so far is saved.");
                ui.horizontal(|ui| {
                    if ui.button("Keep recording").clicked() {
                        self.record.confirm_quit = false;
                    }
                    if ui.button("Stop and quit").clicked() {
                        self.record.confirm_quit = false;
                        self.record.shut_down();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
    }

    /// Recording keeps going on other tabs: pick up a finished take there
    /// too, and keep the tab bar's clock moving.
    pub(crate) fn record_background(&mut self, ctx: &egui::Context) {
        if self.tab == Tab::Record {
            return;
        }
        if let Some(done) = self.record.engine.as_ref().and_then(|e| e.take_finished()) {
            self.take_done(done);
        }
        if self.record.is_recording() {
            ctx.request_repaint_after(Duration::from_millis(500));
        } else if self.record.engine.is_some() {
            // Nobody is looking at the levels: close the input.
            self.record.engine = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_sizes_read_well() {
        assert_eq!(clock(3723), "1:02:03");
        assert_eq!(size(2_147_483_647), "2.1 GB");
        assert_eq!(size(5_000_000), "5 MB");
        assert_eq!(duration_words(5 * 3600 + 20 * 60), "5 h 20 min");
        assert_eq!(duration_words(600), "10 min");
    }
}
